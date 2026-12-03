use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use pipewire as pw;
use pw::properties::properties;
use pw::spa;
use spa::param::audio::{AudioFormat, AudioInfoRaw};
use spa::pod::Pod;

use crate::dsp::{DspCommand, DspEngine};

const MAX_SCRATCH_FRAMES: usize = 4096;
const AUDIO_RING_CAPACITY: usize = 32768;
const MAX_RING_LATENCY_SAMPLES: usize = 4096;
const SPECTRUM_RING_CAPACITY: usize = 16384;
const DEFAULT_SAMPLE_RATE: u32 = 48_000;
const LINK_GROUP: &str = "rustfx-sink";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDevice {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub is_virtual: bool,
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    DevicesChanged(Vec<OutputDevice>),
    DefaultSinkChanged(bool),
    EngineReady,
    EngineError(String),
}

enum PwControl {
    SelectOutput(Option<String>),
    SampleRateChanged,
    EnforceUnityPlayback {
        channels: usize,
        reset_volume: bool,
        unmute: bool,
    },
    SetAsDefaultSink,
    Shutdown,
}

pub struct AudioEngine {
    cmd_tx: rtrb::Producer<DspCommand>,
    spec_rx: Option<rtrb::Consumer<f32>>,
    event_rx: mpsc::Receiver<AudioEvent>,
    pw_tx: Option<pw::channel::Sender<PwControl>>,
    clipped: Arc<AtomicBool>,
    active_sample_rate: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl AudioEngine {
    pub fn start(initial_output: Option<String>, sample_rate_hint: u32) -> Self {
        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::<DspCommand>::new(128);
        let (spec_tx, spec_rx) = rtrb::RingBuffer::<f32>::new(SPECTRUM_RING_CAPACITY);
        let (event_tx, event_rx) = mpsc::channel();
        let (pw_tx, pw_rx) = pw::channel::channel::<PwControl>();
        let clipped = Arc::new(AtomicBool::new(false));
        let clipped_rt = Arc::clone(&clipped);

        let sr = if sample_rate_hint > 0 {
            sample_rate_hint
        } else {
            DEFAULT_SAMPLE_RATE
        };
        let active_sample_rate = Arc::new(AtomicU32::new(sr));
        let active_sr_rt = Arc::clone(&active_sample_rate);

        let pw_tx_internal = pw_tx.clone();
        let event_tx_spawn_err = event_tx.clone();
        let thread = match thread::Builder::new()
            .name("rustfx-pipewire".into())
            .spawn(move || {
                let cfg = PipeWireLoopConfig {
                    sample_rate: sr,
                    initial_output,
                    cmd_rx,
                    spec_tx,
                    event_tx: event_tx.clone(),
                    pw_rx,
                    pw_tx_internal,
                    clipped: clipped_rt,
                    active_sample_rate: active_sr_rt,
                };
                if let Err(err) = run_pipewire_loop(cfg) {
                    let _ = event_tx.send(AudioEvent::EngineError(err));
                }
            }) {
            Ok(handle) => Some(handle),
            Err(err) => {
                let _ = event_tx_spawn_err.send(AudioEvent::EngineError(format!(
                    "Failed to spawn PipeWire thread: {err}"
                )));
                None
            }
        };

        Self {
            cmd_tx,
            spec_rx: Some(spec_rx),
            event_rx,
            pw_tx: Some(pw_tx),
            clipped,
            active_sample_rate,
            thread,
        }
    }

    pub fn active_sample_rate(&self) -> u32 {
        self.active_sample_rate.load(Ordering::Relaxed)
    }

    pub fn clipped_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.clipped)
    }

    pub fn take_spectrum_consumer(&mut self) -> Option<rtrb::Consumer<f32>> {
        self.spec_rx.take()
    }

    #[must_use]
    pub fn send_dsp_command(&mut self, cmd: DspCommand) -> bool {
        self.cmd_tx.push(cmd).is_ok()
    }

    pub fn select_output(&self, node_name: Option<String>) {
        if let Some(tx) = &self.pw_tx {
            let _ = tx.send(PwControl::SelectOutput(node_name));
        }
    }

    pub fn set_as_default_sink(&self) {
        if let Some(tx) = &self.pw_tx {
            let _ = tx.send(PwControl::SetAsDefaultSink);
        }
    }

    pub fn try_recv_event(&self) -> Option<AudioEvent> {
        self.event_rx.try_recv().ok()
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        if let Some(tx) = self.pw_tx.take() {
            let _ = tx.send(PwControl::Shutdown);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

struct CaptureParamData {
    sample_rate: u32,
    active_sample_rate: Arc<AtomicU32>,
    negotiated_rate: Arc<AtomicU32>,
    negotiated_channels: Arc<AtomicU32>,
    pw_tx_internal: pw::channel::Sender<PwControl>,
}

struct CaptureData {
    dsp: DspEngine,
    cmd_rx: rtrb::Consumer<DspCommand>,
    audio_tx: rtrb::Producer<f32>,
    swap_tx_rx: rtrb::Consumer<rtrb::Producer<f32>>,
    swap_ret_tx: rtrb::Producer<rtrb::Producer<f32>>,
    spec_tx: rtrb::Producer<f32>,
    scratch: [f32; MAX_SCRATCH_FRAMES * 2],
    current_rate: u32,
    negotiated_rate: Arc<AtomicU32>,
    negotiated_channels: Arc<AtomicU32>,
}

struct CaptureStream {
    // Listeners MUST be declared before `stream`: `Drop::drop` disconnects the
    // stream first (halting RT callbacks), then listeners unhook while `stream`
    // is still alive, and finally `stream` destroys the PipeWire object.
    _param_listener: pw::stream::StreamListener<CaptureParamData>,
    _process_listener: pw::stream::StreamListener<CaptureData>,
    stream: pw::stream::StreamRc,
}

impl Drop for CaptureStream {
    fn drop(&mut self) {
        let _ = self.stream.disconnect();
    }
}

struct CaptureStreamConfig {
    sample_rate: u32,
    cmd_rx: rtrb::Consumer<DspCommand>,
    audio_tx: rtrb::Producer<f32>,
    swap_tx_rx: rtrb::Consumer<rtrb::Producer<f32>>,
    swap_ret_tx: rtrb::Producer<rtrb::Producer<f32>>,
    spec_tx: rtrb::Producer<f32>,
    clipped: Arc<AtomicBool>,
    active_sample_rate: Arc<AtomicU32>,
    pw_tx_internal: pw::channel::Sender<PwControl>,
}

struct PipeWireLoopConfig {
    sample_rate: u32,
    initial_output: Option<String>,
    cmd_rx: rtrb::Consumer<DspCommand>,
    spec_tx: rtrb::Producer<f32>,
    event_tx: mpsc::Sender<AudioEvent>,
    pw_rx: pw::channel::Receiver<PwControl>,
    pw_tx_internal: pw::channel::Sender<PwControl>,
    clipped: Arc<AtomicBool>,
    active_sample_rate: Arc<AtomicU32>,
}

struct PlaybackParamData {
    pw_tx_internal: pw::channel::Sender<PwControl>,
    negotiated_channels: Arc<AtomicU32>,
}

struct PlaybackData {
    audio_rx: rtrb::Consumer<f32>,
    negotiated_channels: Arc<AtomicU32>,
    fade_in_rem: usize,
}

struct PlaybackStream {
    // Listeners MUST be declared before `stream` so `Drop::drop` disconnects
    // first, listeners unhook cleanly, and `stream` drops last.
    _param_listener: pw::stream::StreamListener<PlaybackParamData>,
    _process_listener: pw::stream::StreamListener<PlaybackData>,
    stream: pw::stream::StreamRc,
}

impl Drop for PlaybackStream {
    fn drop(&mut self) {
        let _ = self.stream.disconnect();
    }
}

impl PlaybackStream {
    fn disconnect_and_unregister(self) {
        drop(self);
    }
}

fn build_audio_format_pod(buf: &mut Vec<u8>, sample_rate: u32) -> Result<&Pod, String> {
    buf.clear();
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(sample_rate);
    info.set_channels(2);
    let obj = spa::pod::Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Format,
        id: spa::sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    };
    let cursor = std::io::Cursor::new(&mut *buf);
    spa::pod::serialize::PodSerializer::serialize(cursor, &spa::pod::Value::Object(obj))
        .map_err(|e| format!("Failed to serialize PipeWire format pod: {e:?}"))?;
    Pod::from_bytes(buf.as_slice()).ok_or_else(|| "Serialized format pod was invalid".to_string())
}

fn create_virtual_sink_stream(
    core: &pw::core::CoreRc,
    cfg: CaptureStreamConfig,
) -> Result<CaptureStream, String> {
    // True virtual Audio/Sink without AUTOCONNECT so client playback apps link into it
    // and PipeWire schedules it together with RustFx Output in LINK_GROUP.
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CLASS => "Audio/Sink",
        *pw::keys::NODE_NAME => "RustFx",
        *pw::keys::NODE_DESCRIPTION => "RustFx",
        *pw::keys::NODE_VIRTUAL => "true",
        *pw::keys::AUDIO_CHANNELS => "2",
        "audio.position" => "FL,FR",
        "node.group" => LINK_GROUP,
        "node.pause-on-idle" => "false",
        "node.always-process" => "true",
    };

    let stream = pw::stream::StreamRc::new(core.clone(), "RustFx", props)
        .map_err(|e| format!("Failed to create RustFx virtual sink stream: {e}"))?;

    let negotiated_rate = Arc::new(AtomicU32::new(cfg.sample_rate));
    let negotiated_channels = Arc::new(AtomicU32::new(2));

    let param_data = CaptureParamData {
        sample_rate: cfg.sample_rate,
        active_sample_rate: cfg.active_sample_rate,
        negotiated_rate: Arc::clone(&negotiated_rate),
        negotiated_channels: Arc::clone(&negotiated_channels),
        pw_tx_internal: cfg.pw_tx_internal,
    };

    let mut dsp = DspEngine::new(cfg.sample_rate as f32);
    dsp.clipped = cfg.clipped;
    let process_data = CaptureData {
        dsp,
        cmd_rx: cfg.cmd_rx,
        audio_tx: cfg.audio_tx,
        swap_tx_rx: cfg.swap_tx_rx,
        swap_ret_tx: cfg.swap_ret_tx,
        spec_tx: cfg.spec_tx,
        scratch: [0.0; MAX_SCRATCH_FRAMES * 2],
        current_rate: cfg.sample_rate,
        negotiated_rate,
        negotiated_channels,
    };

    // Separate MainLoop (`param_changed`) and RT (`process`) listeners prevent
    // concurrent `&mut` aliasing UB across PipeWire's MainLoop and RT threads.
    let param_listener = stream
        .add_local_listener_with_user_data(param_data)
        .param_changed(|_, user_data, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            let mut info = AudioInfoRaw::new();
            if info.parse(param).is_ok() {
                let rate = info.rate();
                let ch = info.channels();
                if rate > 0 && rate != user_data.sample_rate {
                    user_data.sample_rate = rate;
                    user_data.active_sample_rate.store(rate, Ordering::Relaxed);
                    user_data.negotiated_rate.store(rate, Ordering::Relaxed);
                    let _ = user_data.pw_tx_internal.send(PwControl::SampleRateChanged);
                }
                if ch > 0 {
                    user_data.negotiated_channels.store(ch, Ordering::Relaxed);
                }
            }
        })
        .register()
        .map_err(|e| format!("Failed to register capture param listener: {e}"))?;

    let process_listener = stream
        .add_local_listener_with_user_data(process_data)
        .process(|stream, user_data| {
            let rate = user_data.negotiated_rate.load(Ordering::Relaxed);
            if rate > 0 && rate != user_data.current_rate {
                user_data.current_rate = rate;
                user_data.dsp.set_sample_rate(rate as f32);
            }

            while !user_data.swap_ret_tx.is_full()
                && let Ok(new_tx) = user_data.swap_tx_rx.pop()
            {
                let old_tx = std::mem::replace(&mut user_data.audio_tx, new_tx);
                let _ = user_data.swap_ret_tx.push(old_tx);
            }

            while let Ok(cmd) = user_data.cmd_rx.pop() {
                user_data.dsp.apply_command(cmd);
            }

            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let datas = buffer.datas_mut();
            if datas.is_empty() {
                return;
            }

            let ch = user_data.negotiated_channels.load(Ordering::Relaxed).max(1) as usize;
            let chunk_size = datas[0].chunk().size() as usize;
            let chunk_offset = datas[0].chunk().offset() as usize;
            let Some(raw) = datas[0].data() else {
                return;
            };
            if chunk_size == 0 || chunk_offset >= raw.len() {
                return;
            }
            let valid_end = (chunk_offset + chunk_size).min(raw.len());
            let bytes = &raw[chunk_offset..valid_end];

            let bytes_per_frame = ch * 4;
            let total_frames = bytes.len() / bytes_per_frame;
            if total_frames == 0 {
                return;
            }

            let mut frame_offset = 0;
            while frame_offset < total_frames {
                let n_frames = (total_frames - frame_offset).min(MAX_SCRATCH_FRAMES);
                let chunk_bytes = &bytes[frame_offset * bytes_per_frame..];

                if ch >= 2 {
                    for i in 0..n_frames {
                        let base = i * bytes_per_frame;
                        let l = f32::from_le_bytes([
                            chunk_bytes[base],
                            chunk_bytes[base + 1],
                            chunk_bytes[base + 2],
                            chunk_bytes[base + 3],
                        ]);
                        let r = f32::from_le_bytes([
                            chunk_bytes[base + 4],
                            chunk_bytes[base + 5],
                            chunk_bytes[base + 6],
                            chunk_bytes[base + 7],
                        ]);
                        user_data.scratch[i * 2] = l;
                        user_data.scratch[i * 2 + 1] = r;
                    }
                } else {
                    for i in 0..n_frames {
                        let base = i * 4;
                        let m = f32::from_le_bytes([
                            chunk_bytes[base],
                            chunk_bytes[base + 1],
                            chunk_bytes[base + 2],
                            chunk_bytes[base + 3],
                        ]);
                        user_data.scratch[i * 2] = m;
                        user_data.scratch[i * 2 + 1] = m;
                    }
                }

                let total_samples = n_frames * 2;
                user_data
                    .dsp
                    .process_stereo_interleaved(&mut user_data.scratch[..total_samples]);

                let write_len = user_data.audio_tx.slots().min(total_samples) & !1usize;
                if write_len > 0
                    && let Ok(mut chunk) = user_data.audio_tx.write_chunk(write_len)
                {
                    let (s1, s2) = chunk.as_mut_slices();
                    let n1 = s1.len().min(write_len);
                    s1[..n1].copy_from_slice(&user_data.scratch[..n1]);
                    let rem = write_len - n1;
                    if rem > 0 {
                        s2[..rem].copy_from_slice(&user_data.scratch[n1..write_len]);
                    }
                    chunk.commit_all();
                }

                if user_data.dsp.power_on || user_data.dsp.bypass_mix > 0.0 {
                    let spec_avail = user_data.spec_tx.slots().min(n_frames);
                    if spec_avail > 0
                        && let Ok(mut chunk) = user_data.spec_tx.write_chunk(spec_avail)
                    {
                        let (s1, s2) = chunk.as_mut_slices();
                        let n1 = s1.len();
                        for (idx, dst) in s1.iter_mut().enumerate() {
                            *dst =
                                0.5 * (user_data.scratch[idx * 2] + user_data.scratch[idx * 2 + 1]);
                        }
                        for (idx, dst) in s2.iter_mut().enumerate() {
                            let fi = n1 + idx;
                            *dst =
                                0.5 * (user_data.scratch[fi * 2] + user_data.scratch[fi * 2 + 1]);
                        }
                        chunk.commit_all();
                    }
                }

                frame_offset += n_frames;
            }
        })
        .register()
        .map_err(|e| format!("Failed to register capture listener: {e}"))?;

    let mut pod_buf = Vec::with_capacity(256);
    let pod = build_audio_format_pod(&mut pod_buf, cfg.sample_rate)?;
    let mut params = [pod];
    stream
        .connect(
            spa::utils::Direction::Input,
            None,
            pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(|e| format!("Failed to connect RustFx capture sink: {e}"))?;

    Ok(CaptureStream {
        _param_listener: param_listener,
        _process_listener: process_listener,
        stream,
    })
}

fn check_playback_props_need_reset(param: &Pod) -> Option<(usize, bool, bool)> {
    let Ok((_, spa::pod::Value::Object(obj))) =
        spa::pod::deserialize::PodDeserializer::deserialize_any_from(param.as_bytes())
    else {
        return None;
    };
    let mut vol_ch = 0usize;
    let mut reset_volume = false;
    let mut unmute = false;
    for prop in obj.properties {
        match (prop.key, prop.value) {
            (
                spa::sys::SPA_PROP_channelVolumes,
                spa::pod::Value::ValueArray(spa::pod::ValueArray::Float(vols)),
            ) if !vols.is_empty() && vols.iter().any(|&v| (v - 1.0).abs() > 1e-4) => {
                vol_ch = vols.len();
            }
            (spa::sys::SPA_PROP_volume, spa::pod::Value::Float(v)) if (v - 1.0).abs() > 1e-4 => {
                reset_volume = true;
            }
            (spa::sys::SPA_PROP_mute, spa::pod::Value::Bool(true)) => {
                unmute = true;
            }
            _ => {}
        }
    }
    if vol_ch > 0 || reset_volume || unmute {
        Some((vol_ch, reset_volume, unmute))
    } else {
        None
    }
}

fn create_playback_stream(
    core: &pw::core::CoreRc,
    sample_rate: u32,
    target_node: Option<&str>,
    audio_rx: rtrb::Consumer<f32>,
    pw_tx_internal: pw::channel::Sender<PwControl>,
) -> Result<PlaybackStream, String> {
    // Non-passive output stream in LINK_GROUP keeps the physical sink clock running
    // continuously so clients routed into RustFx never stall in [init]/[paused].
    // Marked as DSP/virtual with state restoration disabled so WirePlumber never
    // attenuates this internal bridge below unity gain (user controls volume on the RustFx sink).
    let mut props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Playback",
        *pw::keys::MEDIA_ROLE => "DSP",
        *pw::keys::NODE_NAME => "RustFx Output",
        *pw::keys::NODE_DESCRIPTION => "RustFx Output",
        *pw::keys::NODE_VIRTUAL => "true",
        *pw::keys::AUDIO_CHANNELS => "2",
        "audio.position" => "FL,FR",
        "node.group" => LINK_GROUP,
        "node.passive" => "false",
        "node.dont-reconnect" => "true",
        "state.restore-props" => "false",
        "state.restore-target" => "false",
    };
    if let Some(target) = target_node {
        props.insert(*pw::keys::TARGET_OBJECT, target);
    }

    let stream = pw::stream::StreamRc::new(core.clone(), "RustFx Output", props)
        .map_err(|e| format!("Failed to create playback stream: {e}"))?;

    let negotiated_channels = Arc::new(AtomicU32::new(2));
    let param_data = PlaybackParamData {
        pw_tx_internal,
        negotiated_channels: Arc::clone(&negotiated_channels),
    };
    let process_data = PlaybackData {
        audio_rx,
        negotiated_channels,
        fade_in_rem: 0,
    };

    let param_listener = stream
        .add_local_listener_with_user_data(param_data)
        .param_changed(|_, user_data, id, param| {
            let Some(param) = param else { return };
            if id == spa::param::ParamType::Format.as_raw() {
                let mut info = AudioInfoRaw::new();
                if info.parse(param).is_ok() && info.channels() > 0 {
                    user_data
                        .negotiated_channels
                        .store(info.channels(), Ordering::Relaxed);
                }
            } else if id == spa::param::ParamType::Props.as_raw()
                && let Some((channels, reset_volume, unmute)) =
                    check_playback_props_need_reset(param)
            {
                let _ = user_data
                    .pw_tx_internal
                    .send(PwControl::EnforceUnityPlayback {
                        channels,
                        reset_volume,
                        unmute,
                    });
            }
        })
        .register()
        .map_err(|e| format!("Failed to register playback param listener: {e}"))?;

    let process_listener = stream
        .add_local_listener_with_user_data(process_data)
        .process(|stream, user_data| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let requested_frames = buffer.requested() as usize;
            let datas = buffer.datas_mut();
            if datas.is_empty() {
                return;
            }
            let ch = user_data.negotiated_channels.load(Ordering::Relaxed).max(1) as usize;
            let stride = ch * 4;
            let Some(raw) = datas[0].data() else {
                return;
            };
            let max_frames = raw.len() / stride;
            let n_frames = if requested_frames > 0 {
                requested_frames.min(max_frames)
            } else {
                max_frames.min(512)
            };
            if n_frames == 0 {
                return;
            }

            let needed_stereo = n_frames * 2;
            let available = user_data.audio_rx.slots();
            let mut dropped_excess = false;
            if available > MAX_RING_LATENCY_SAMPLES + needed_stereo {
                let excess = (available - MAX_RING_LATENCY_SAMPLES) & !1usize;
                if let Ok(chunk) = user_data.audio_rx.read_chunk(excess) {
                    chunk.commit_all();
                    dropped_excess = true;
                }
            }

            let avail_now = user_data.audio_rx.slots();
            let to_read = (avail_now & !1usize).min(needed_stereo);
            let read_frames = to_read / 2;
            let is_underrun = read_frames < n_frames;
            if dropped_excess {
                user_data.fade_in_rem = 64;
            }

            if read_frames > 0
                && let Ok(chunk) = user_data.audio_rx.read_chunk(read_frames * 2)
            {
                let (s1, s2) = chunk.as_slices();
                let get_sample = |i: usize| -> f32 {
                    if i < s1.len() {
                        s1[i]
                    } else {
                        s2[i - s1.len()]
                    }
                };
                let fade_out_len = if is_underrun { read_frames.min(64) } else { 0 };
                let fade_out_start = read_frames.saturating_sub(fade_out_len);

                for out_frame in 0..read_frames {
                    let mut gain = 1.0_f32;
                    if user_data.fade_in_rem > 0 {
                        gain *= (65 - user_data.fade_in_rem) as f32 / 64.0;
                        user_data.fade_in_rem -= 1;
                    }
                    if out_frame >= fade_out_start && fade_out_len > 0 {
                        let rem = read_frames - out_frame;
                        gain *= rem as f32 / fade_out_len as f32;
                    }
                    let l = get_sample(out_frame * 2) * gain;
                    let r = get_sample(out_frame * 2 + 1) * gain;
                    let lb = l.to_le_bytes();
                    let rb = r.to_le_bytes();
                    let base = out_frame * stride;
                    if ch >= 2 {
                        raw[base..base + 4].copy_from_slice(&lb);
                        raw[base + 4..base + 8].copy_from_slice(&rb);
                        for extra in 2..ch {
                            let eb = base + extra * 4;
                            raw[eb..eb + 4].fill(0);
                        }
                    } else {
                        let mb = (0.5 * (l + r)).to_le_bytes();
                        raw[base..base + 4].copy_from_slice(&mb);
                    }
                }
                chunk.commit_all();
            }

            if is_underrun {
                user_data.fade_in_rem = 64;
                raw[read_frames * stride..n_frames * stride].fill(0);
            }

            let chunk_meta = datas[0].chunk_mut();
            *chunk_meta.offset_mut() = 0;
            *chunk_meta.size_mut() = (n_frames * stride) as u32;
            *chunk_meta.stride_mut() = stride as i32;
        })
        .register()
        .map_err(|e| format!("Failed to register playback listener: {e}"))?;

    let mut pod_buf = Vec::with_capacity(256);
    let pod = build_audio_format_pod(&mut pod_buf, sample_rate)?;
    let mut params = [pod];
    stream
        .connect(
            spa::utils::Direction::Output,
            None,
            pw::stream::StreamFlags::AUTOCONNECT
                | pw::stream::StreamFlags::MAP_BUFFERS
                | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(|e| format!("Failed to connect playback stream: {e}"))?;

    Ok(PlaybackStream {
        _param_listener: param_listener,
        _process_listener: process_listener,
        stream,
    })
}

fn sorted_output_devices(map: &BTreeMap<u32, OutputDevice>) -> Vec<OutputDevice> {
    let mut devs: Vec<OutputDevice> = map.values().cloned().collect();
    devs.sort_by(|a, b| {
        a.is_virtual
            .cmp(&b.is_virtual)
            .then_with(|| a.description.cmp(&b.description))
    });
    devs
}

fn resolve_target_node<'a>(
    selected: &'a Option<String>,
    default_sink: &'a Option<String>,
    devices: &'a BTreeMap<u32, OutputDevice>,
) -> Option<&'a str> {
    if let Some(name) = selected
        && devices.values().any(|d| d.name == *name)
    {
        return Some(name.as_str());
    }
    if let Some(def_name) = default_sink
        && devices.values().any(|d| d.name == *def_name)
    {
        return Some(def_name.as_str());
    }
    // Prefer non-HDMI physical sinks automatically (e.g., Speakers/Headphones over unused DP/HDMI)
    // while avoiding any loopback into RustFx itself.
    devices
        .values()
        .filter(|d| !d.is_virtual && !d.name.contains("HDMI") && !d.name.contains("hdmi"))
        .min_by_key(|d| d.id)
        .or_else(|| {
            devices
                .values()
                .filter(|d| !d.is_virtual)
                .min_by_key(|d| d.id)
        })
        .or_else(|| devices.values().min_by_key(|d| d.id))
        .map(|d| d.name.as_str())
}

fn parse_metadata_sink_name(json_val: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(json_val).ok()?;
    let name = parsed.get("name")?.as_str()?;
    if name.is_empty() || name == "RustFx" || name == "RustFx Output" {
        return None;
    }
    Some(name.to_string())
}

struct PlaybackRouter {
    core: pw::core::CoreRc,
    active_sample_rate: Arc<AtomicU32>,
    playback_sample_rate: u32,
    devices: BTreeMap<u32, OutputDevice>,
    selected_output: Option<String>,
    default_physical_sink: Option<String>,
    active_target: Option<String>,
    playback_slot: Option<PlaybackStream>,
    initial_rx: Option<rtrb::Consumer<f32>>,
    swap_tx_tx: rtrb::Producer<rtrb::Producer<f32>>,
    swap_ret_rx: rtrb::Consumer<rtrb::Producer<f32>>,
    pw_tx_internal: pw::channel::Sender<PwControl>,
    event_tx: mpsc::Sender<AudioEvent>,
}

impl PlaybackRouter {
    fn sync_target(&mut self) {
        while let Ok(old_prod) = self.swap_ret_rx.pop() {
            drop(old_prod);
        }

        let desired = resolve_target_node(
            &self.selected_output,
            &self.default_physical_sink,
            &self.devices,
        )
        .map(|s| s.to_string());

        let Some(target) = desired else {
            if let Some(old) = self.playback_slot.take() {
                old.disconnect_and_unregister();
            }
            self.active_target = None;
            return;
        };

        let sr = self.active_sample_rate.load(Ordering::Relaxed);
        if self.playback_slot.is_some()
            && self.active_target.as_deref() == Some(target.as_str())
            && self.playback_sample_rate == sr
        {
            return;
        }

        if self.playback_slot.is_none()
            && let Some(rx) = self.initial_rx.take()
        {
            match create_playback_stream(
                &self.core,
                sr,
                Some(target.as_str()),
                rx,
                self.pw_tx_internal.clone(),
            ) {
                Ok(pair) => {
                    self.active_target = Some(target);
                    self.playback_sample_rate = sr;
                    self.playback_slot = Some(pair);
                }
                Err(err) => {
                    let _ = self.event_tx.send(AudioEvent::EngineError(err));
                }
            }
            return;
        }

        let (new_tx, new_rx) = rtrb::RingBuffer::<f32>::new(AUDIO_RING_CAPACITY);
        match create_playback_stream(
            &self.core,
            sr,
            Some(target.as_str()),
            new_rx,
            self.pw_tx_internal.clone(),
        ) {
            Ok(slot) => {
                if self.swap_tx_tx.push(new_tx).is_err() {
                    slot.disconnect_and_unregister();
                    return;
                }
                if let Some(old) = self.playback_slot.take() {
                    old.disconnect_and_unregister();
                }
                self.active_target = Some(target);
                self.playback_sample_rate = sr;
                self.playback_slot = Some(slot);
            }
            Err(err) => {
                let _ = self.event_tx.send(AudioEvent::EngineError(err));
            }
        }
    }
}

fn run_pipewire_loop(cfg: PipeWireLoopConfig) -> Result<(), String> {
    pw::init();

    let mainloop = pw::main_loop::MainLoopRc::new(None)
        .map_err(|e| format!("Failed to create PipeWire MainLoop: {e}"))?;
    let context = pw::context::ContextRc::new(&mainloop, None)
        .map_err(|e| format!("Failed to create PipeWire Context: {e}"))?;
    let core = context
        .connect_rc(None)
        .map_err(|e| format!("Failed to connect to PipeWire daemon: {e}"))?;

    let (audio_tx, audio_rx) = rtrb::RingBuffer::<f32>::new(AUDIO_RING_CAPACITY);
    let (swap_tx_tx, swap_tx_rx) = rtrb::RingBuffer::<rtrb::Producer<f32>>::new(32);
    let (swap_ret_tx, swap_ret_rx) = rtrb::RingBuffer::<rtrb::Producer<f32>>::new(32);

    let _capture = create_virtual_sink_stream(
        &core,
        CaptureStreamConfig {
            sample_rate: cfg.sample_rate,
            cmd_rx: cfg.cmd_rx,
            audio_tx,
            swap_tx_rx,
            swap_ret_tx,
            spec_tx: cfg.spec_tx,
            clipped: cfg.clipped,
            active_sample_rate: Arc::clone(&cfg.active_sample_rate),
            pw_tx_internal: cfg.pw_tx_internal.clone(),
        },
    )?;

    let router = Rc::new(RefCell::new(PlaybackRouter {
        core: core.clone(),
        active_sample_rate: cfg.active_sample_rate,
        playback_sample_rate: cfg.sample_rate,
        devices: BTreeMap::new(),
        selected_output: cfg.initial_output,
        default_physical_sink: None,
        active_target: None,
        playback_slot: None,
        initial_rx: Some(audio_rx),
        swap_tx_tx,
        swap_ret_rx,
        pw_tx_internal: cfg.pw_tx_internal,
        event_tx: cfg.event_tx.clone(),
    }));

    let registry = core
        .get_registry_rc()
        .map_err(|e| format!("Failed to acquire PipeWire registry: {e}"))?;
    let registry_bind = registry.clone();

    // Store `(global_id, listener, metadata)` with listener BEFORE proxy so
    // `MetadataListener` unhooks cleanly before `pw_proxy_destroy` on drop.
    let meta_proxies: Rc<
        RefCell<Vec<(u32, pw::metadata::MetadataListener, pw::metadata::Metadata)>>,
    > = Rc::new(RefCell::new(Vec::new()));

    let router_add = router.clone();
    let router_rem = router.clone();
    let ev_add = cfg.event_tx.clone();
    let ev_rem = cfg.event_tx.clone();
    let ev_meta = cfg.event_tx.clone();
    let meta_add = meta_proxies.clone();
    let meta_rem = meta_proxies.clone();

    let _reg_listener = registry
        .add_listener_local()
        .global(move |global| {
            let Some(props) = global.props else {
                return;
            };

            if global.type_ == pw::types::ObjectType::Metadata
                && props.get("metadata.name") == Some("default")
            {
                if let Ok(meta) = registry_bind.bind::<pw::metadata::Metadata, _>(global) {
                    let r_meta = router_add.clone();
                    let ev_m = ev_meta.clone();
                    let listener = meta
                        .add_listener_local()
                        .property(move |subject, key, _ty, value| {
                            if subject == 0
                                && key == Some("default.audio.sink")
                                && let Some(val_str) = value
                            {
                                let is_rustfx = serde_json::from_str::<serde_json::Value>(val_str)
                                    .ok()
                                    .and_then(|v| v.get("name")?.as_str().map(|n| n == "RustFx"))
                                    .unwrap_or(false);
                                let _ = ev_m.send(AudioEvent::DefaultSinkChanged(is_rustfx));
                                if let Some(name) = parse_metadata_sink_name(val_str) {
                                    let mut rt = r_meta.borrow_mut();
                                    rt.default_physical_sink = Some(name);
                                    rt.sync_target();
                                }
                            }
                            0
                        })
                        .register();
                    meta_add.borrow_mut().push((global.id, listener, meta));
                }
                return;
            }

            if global.type_ != pw::types::ObjectType::Node {
                return;
            }
            let media_class = props.get(*pw::keys::MEDIA_CLASS).unwrap_or("");
            if media_class != "Audio/Sink" {
                return;
            }
            let name = props.get(*pw::keys::NODE_NAME).unwrap_or("");
            if name.is_empty() || name == "RustFx" || name == "RustFx Output" {
                return;
            }
            let desc = props
                .get(*pw::keys::NODE_DESCRIPTION)
                .or_else(|| props.get(*pw::keys::NODE_NICK))
                .unwrap_or(name)
                .to_string();
            let is_virtual = props.get(*pw::keys::NODE_VIRTUAL) == Some("true")
                || name.contains("virtual")
                || name.contains("loopback");

            let dev = OutputDevice {
                id: global.id,
                name: name.to_string(),
                description: desc,
                is_virtual,
            };

            let mut rt = router_add.borrow_mut();
            rt.devices.insert(global.id, dev);
            let sorted = sorted_output_devices(&rt.devices);
            let _ = ev_add.send(AudioEvent::DevicesChanged(sorted));
            rt.sync_target();
        })
        .global_remove(move |id| {
            meta_rem.borrow_mut().retain(|(gid, _, _)| *gid != id);
            let mut rt = router_rem.borrow_mut();
            if rt.devices.remove(&id).is_some() {
                let sorted = sorted_output_devices(&rt.devices);
                let _ = ev_rem.send(AudioEvent::DevicesChanged(sorted));
                rt.sync_target();
            }
        })
        .register();

    let ml_quit = mainloop.clone();
    let router_ctrl = router;
    let meta_ctrl = meta_proxies;

    let _pw_receiver = cfg.pw_rx.attach(mainloop.loop_(), move |msg| match msg {
        PwControl::Shutdown => {
            ml_quit.quit();
        }
        PwControl::SelectOutput(new_sel) => {
            let mut rt = router_ctrl.borrow_mut();
            rt.selected_output = new_sel;
            rt.sync_target();
        }
        PwControl::SampleRateChanged => {
            let mut rt = router_ctrl.borrow_mut();
            rt.sync_target();
        }
        PwControl::EnforceUnityPlayback {
            channels,
            reset_volume,
            unmute,
        } => {
            let rt = router_ctrl.borrow();
            if let Some(slot) = &rt.playback_slot {
                if channels > 0 {
                    let unity = vec![1.0_f32; channels];
                    let _ = slot
                        .stream
                        .set_control(spa::sys::SPA_PROP_channelVolumes, &unity);
                }
                if reset_volume {
                    let _ = slot.stream.set_control(spa::sys::SPA_PROP_volume, &[1.0]);
                }
                if unmute {
                    let _ = slot.stream.set_control(spa::sys::SPA_PROP_mute, &[0.0]);
                }
            }
        }
        PwControl::SetAsDefaultSink => {
            let proxies = meta_ctrl.borrow();
            if let Some((_, _, meta)) = proxies.first() {
                meta.set_property(
                    0,
                    "default.audio.sink",
                    Some("Spa:String:JSON"),
                    Some(r#"{"name":"RustFx"}"#),
                );
            }
        }
    });

    let _ = cfg.event_tx.send(AudioEvent::EngineReady);
    mainloop.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: u32, name: &str, description: &str, is_virtual: bool) -> OutputDevice {
        OutputDevice {
            id,
            name: name.to_string(),
            description: description.to_string(),
            is_virtual,
        }
    }

    #[test]
    fn parse_metadata_sink_name_filters_self_and_invalid() {
        assert_eq!(
            parse_metadata_sink_name(r#"{"name":"alsa_output.pci-0000"}"#).as_deref(),
            Some("alsa_output.pci-0000")
        );
        assert_eq!(parse_metadata_sink_name(r#"{"name":"RustFx"}"#), None);
        assert_eq!(
            parse_metadata_sink_name(r#"{"name":"RustFx Output"}"#),
            None
        );
        assert_eq!(parse_metadata_sink_name(r#"{"name":""}"#), None);
        assert_eq!(parse_metadata_sink_name("not json"), None);
    }

    #[test]
    fn resolve_target_node_prefers_selected_then_default_then_non_hdmi_physical() {
        let mut map = BTreeMap::new();
        map.insert(1, dev(1, "alsa_output.hdmi-stereo", "HDMI", false));
        map.insert(2, dev(2, "alsa_output.analog-stereo", "Speakers", false));
        map.insert(3, dev(3, "virtual_sink", "Virtual", true));

        assert_eq!(
            resolve_target_node(&Some("alsa_output.hdmi-stereo".into()), &None, &map),
            Some("alsa_output.hdmi-stereo")
        );
        assert_eq!(
            resolve_target_node(
                &Some("missing".into()),
                &Some("alsa_output.hdmi-stereo".into()),
                &map
            ),
            Some("alsa_output.hdmi-stereo")
        );
        assert_eq!(
            resolve_target_node(&None, &None, &map),
            Some("alsa_output.analog-stereo")
        );
    }

    #[test]
    fn sorted_output_devices_places_physical_before_virtual() {
        let mut map = BTreeMap::new();
        map.insert(1, dev(1, "v1", "Zeta Virtual", true));
        map.insert(2, dev(2, "p2", "Beta Speakers", false));
        map.insert(3, dev(3, "p1", "Alpha Headphones", false));

        let sorted = sorted_output_devices(&map);
        let names: Vec<&str> = sorted.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["p1", "p2", "v1"]);
    }
}
