pub mod analyzer;
pub mod biquad;
pub mod effects;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use biquad::{
    BALANCE_MAX, BALANCE_MIN, GraphicEq, MASTER_GAIN_MAX, MASTER_GAIN_MIN, MAX_EQ_BANDS,
    smooth_alpha_secs, valid_sample_rate,
};
use effects::{
    AmbienceEffect, BassBoostEffect, ClarityEffect, DynamicBoostEffect, SurroundEffect,
    VolumeLeveler,
};

const OUTPUT_RAMP_SECS: f64 = 0.005;
const LIMITER_HOLD_SECS: f64 = 0.015;
const LIMITER_RELEASE_SECS: f64 = 0.090;
/// Linear bit-exact passthrough up to -0.087 dBFS so -0.1 dBFS (~0.9885) commercial
/// masters pass untouched without triggering false CLIP warnings.
const LIMITER_KNEE_START: f32 = 0.990;
const LIMITER_CEILING: f32 = 0.999;
const LIMITER_KNEE_HEADROOM: f32 = LIMITER_CEILING - LIMITER_KNEE_START;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Clarity = 0,
    Ambience = 1,
    Surround = 2,
    DynamicBoost = 3,
    BassBoost = 4,
}

impl EffectKind {
    pub const ALL: [EffectKind; 5] = [
        EffectKind::Clarity,
        EffectKind::Ambience,
        EffectKind::Surround,
        EffectKind::DynamicBoost,
        EffectKind::BassBoost,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Clarity => "Clarity",
            EffectKind::Ambience => "Ambience",
            EffectKind::Surround => "Surround Sound",
            EffectKind::DynamicBoost => "Dynamic Boost",
            EffectKind::BassBoost => "Bass Boost",
        }
    }
}

/// Fixed-size Copy preset payload so the UI -> RT ring buffer never allocates.
#[derive(Clone, Copy, Debug)]
pub struct RtPresetPayload {
    pub effects: [f32; 5],
    pub effect_enabled: [bool; 5],
    pub eq_on: bool,
    pub num_bands: usize,
    pub band_freqs: [f32; MAX_EQ_BANDS],
    pub band_gains: [f32; MAX_EQ_BANDS],
    pub master_gain: f32,
    pub volume_leveling: f32,
    pub filter_q: f32,
    pub balance: f32,
}

/// RT-safe command sent from UI to the PipeWire audio callback via `rtrb`.
/// Must remain `Copy` so pushing/popping never allocates on the audio thread.
#[expect(
    clippy::large_enum_variant,
    reason = "DspCommand must remain Copy for zero-alloc RT rtrb ring buffer transfer"
)]
#[derive(Clone, Copy, Debug)]
pub enum DspCommand {
    SetPower(bool),
    SetEffect {
        kind: EffectKind,
        value: f32,
        enabled: bool,
    },
    SetEqOn(bool),
    SetEqBandGain {
        band: usize,
        boost_db: f32,
    },
    SetEqBandFreq {
        band: usize,
        freq_hz: f32,
    },
    SetMasterGain(f32),
    SetVolumeLeveling(f32),
    SetFilterQ(f32),
    SetBalance(f32),
    SetLimiter(bool),
    ApplyPreset(RtPresetPayload),
}

pub struct DspEngine {
    pub power_on: bool,
    pub limiter_enabled: bool,
    pub sample_rate: f32,
    pub eq: GraphicEq,
    pub clarity: ClarityEffect,
    pub ambience: AmbienceEffect,
    pub surround: SurroundEffect,
    pub dynamic_boost: DynamicBoostEffect,
    pub bass_boost: BassBoostEffect,
    pub volume_leveler: VolumeLeveler,
    pub master_gain_db: f32,
    master_gain_lin: f32,
    master_gain_current: f32,
    pub balance_db: f32,
    balance_left: f32,
    balance_left_current: f32,
    balance_right: f32,
    balance_right_current: f32,
    out_smooth_alpha: f32,
    limiter_peak_env: f32,
    limiter_hold_rem: u32,
    limiter_hold_samples: u32,
    limiter_release_beta: f32,
    pub bypass_mix: f32,
    has_processed: bool,
    dry_scratch: [f32; 512],
    pub clipped: Arc<AtomicBool>,
}

impl DspEngine {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let sr64 = sr as f64;
        Self {
            power_on: true,
            limiter_enabled: true,
            sample_rate: sr,
            eq: GraphicEq::new(sr),
            clarity: ClarityEffect::new(sr),
            ambience: AmbienceEffect::new(sr),
            surround: SurroundEffect::new(sr),
            dynamic_boost: DynamicBoostEffect::new(sr),
            bass_boost: BassBoostEffect::new(sr),
            volume_leveler: VolumeLeveler::new(sr),
            master_gain_db: 0.0,
            master_gain_lin: 1.0,
            master_gain_current: 1.0,
            balance_db: 0.0,
            balance_left: 1.0,
            balance_left_current: 1.0,
            balance_right: 1.0,
            balance_right_current: 1.0,
            out_smooth_alpha: smooth_alpha_secs(sr64, OUTPUT_RAMP_SECS),
            limiter_peak_env: 0.0,
            limiter_hold_rem: 0,
            limiter_hold_samples: (LIMITER_HOLD_SECS * sr64).round().max(1.0) as u32,
            limiter_release_beta: (-1.0 / (LIMITER_RELEASE_SECS * sr64)).exp() as f32,
            bypass_mix: 1.0,
            has_processed: false,
            dry_scratch: [0.0; 512],
            clipped: Arc::new(AtomicBool::new(false)),
        }
    }

    #[inline]
    fn is_silently_bypassed(&self) -> bool {
        !self.has_processed || (!self.power_on && self.bypass_mix <= 0.0)
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite()
            || sample_rate <= 0.0
            || (sample_rate - self.sample_rate).abs() < 1.0
        {
            return;
        }
        self.sample_rate = sample_rate;
        let sr64 = sample_rate as f64;
        self.out_smooth_alpha = smooth_alpha_secs(sr64, OUTPUT_RAMP_SECS);
        self.limiter_hold_samples = (LIMITER_HOLD_SECS * sr64).round().max(1.0) as u32;
        self.limiter_release_beta = (-1.0 / (LIMITER_RELEASE_SECS * sr64)).exp() as f32;
        self.eq.set_sample_rate(sample_rate);
        self.clarity.set_sample_rate(sample_rate);
        self.ambience.set_sample_rate(sample_rate);
        self.surround.set_sample_rate(sample_rate);
        self.dynamic_boost.set_sample_rate(sample_rate);
        self.bass_boost.set_sample_rate(sample_rate);
        self.volume_leveler.set_sample_rate(sample_rate);
    }

    pub fn set_master_gain(&mut self, gain_db: f32) {
        self.master_gain_db = if gain_db.is_finite() {
            gain_db.clamp(MASTER_GAIN_MIN, MASTER_GAIN_MAX)
        } else {
            0.0
        };
        self.master_gain_lin = 10.0_f32.powf(self.master_gain_db / 20.0);
        if self.is_silently_bypassed() {
            self.master_gain_current = self.master_gain_lin;
        }
    }

    pub fn set_balance(&mut self, balance_db: f32) {
        self.balance_db = if balance_db.is_finite() {
            balance_db.clamp(BALANCE_MIN, BALANCE_MAX)
        } else {
            0.0
        };
        self.balance_left = if self.balance_db > 0.0 {
            10.0_f32.powf(-self.balance_db / 20.0)
        } else {
            1.0
        };
        self.balance_right = if self.balance_db < 0.0 {
            10.0_f32.powf(self.balance_db / 20.0)
        } else {
            1.0
        };
        if self.is_silently_bypassed() {
            self.balance_left_current = self.balance_left;
            self.balance_right_current = self.balance_right;
        }
    }

    pub fn apply_command(&mut self, cmd: DspCommand) {
        let snap = self.is_silently_bypassed();
        match cmd {
            DspCommand::SetPower(on) => {
                self.power_on = on;
                if !self.has_processed {
                    self.bypass_mix = if on { 1.0 } else { 0.0 };
                }
            }
            DspCommand::SetEffect {
                kind,
                value,
                enabled,
            } => match kind {
                EffectKind::Clarity => {
                    self.clarity.set_value(value, enabled);
                    if snap {
                        self.clarity.snap_to_target();
                    }
                }
                EffectKind::Ambience => {
                    self.ambience.set_value(value, enabled);
                    if snap {
                        self.ambience.snap_to_target();
                    }
                }
                EffectKind::Surround => {
                    self.surround.set_value(value, enabled);
                    if snap {
                        self.surround.snap_to_target();
                    }
                }
                EffectKind::DynamicBoost => {
                    self.dynamic_boost.set_value(value, enabled);
                    if snap {
                        self.dynamic_boost.snap_to_target();
                    }
                }
                EffectKind::BassBoost => {
                    self.bass_boost.set_value(value, enabled);
                    if snap {
                        self.bass_boost.snap_to_target();
                    }
                }
            },
            DspCommand::SetEqOn(on) => self.eq.set_eq_on(on),
            DspCommand::SetEqBandGain { band, boost_db } => self.eq.set_band_boost(band, boost_db),
            DspCommand::SetEqBandFreq { band, freq_hz } => self.eq.set_band_freq(band, freq_hz),
            DspCommand::SetMasterGain(db) => self.set_master_gain(db),
            DspCommand::SetVolumeLeveling(v) => {
                self.volume_leveler.set_value(v);
                if snap {
                    self.volume_leveler.snap_to_target();
                }
            }
            DspCommand::SetFilterQ(q) => self.eq.set_q_multiplier(q),
            DspCommand::SetBalance(db) => self.set_balance(db),
            DspCommand::SetLimiter(on) => {
                self.limiter_enabled = on;
                if !on {
                    self.limiter_peak_env = 0.0;
                    self.limiter_hold_rem = 0;
                }
            }
            DspCommand::ApplyPreset(p) => {
                self.eq.apply_preset(&p, snap);
                let c = EffectKind::Clarity as usize;
                let a = EffectKind::Ambience as usize;
                let s = EffectKind::Surround as usize;
                let d = EffectKind::DynamicBoost as usize;
                let b = EffectKind::BassBoost as usize;
                self.clarity.set_value(p.effects[c], p.effect_enabled[c]);
                self.ambience.set_value(p.effects[a], p.effect_enabled[a]);
                self.surround.set_value(p.effects[s], p.effect_enabled[s]);
                self.dynamic_boost
                    .set_value(p.effects[d], p.effect_enabled[d]);
                self.bass_boost.set_value(p.effects[b], p.effect_enabled[b]);
                self.volume_leveler.set_value(p.volume_leveling);
                if snap {
                    self.clarity.snap_to_target();
                    self.ambience.snap_to_target();
                    self.surround.snap_to_target();
                    self.dynamic_boost.snap_to_target();
                    self.bass_boost.snap_to_target();
                    self.volume_leveler.snap_to_target();
                }
                self.set_master_gain(p.master_gain);
                self.set_balance(p.balance);
            }
        }
    }

    /// Processes interleaved stereo `f32` audio in-place. Zero heap allocations.
    #[inline]
    pub fn process_stereo_interleaved(&mut self, samples: &mut [f32]) {
        self.has_processed = true;
        let target_mix = if self.power_on { 1.0 } else { 0.0 };
        if !self.power_on && self.bypass_mix <= 0.0 {
            return;
        }

        let step = 1.0 / (0.008 * self.sample_rate.max(8000.0));
        let target_master = self.master_gain_lin;
        let target_bal_l = self.balance_left;
        let target_bal_r = self.balance_right;
        let out_smooth = self.out_smooth_alpha;

        for chunk in samples.chunks_mut(self.dry_scratch.len()) {
            if !self.power_on && self.bypass_mix <= 0.0 {
                break;
            }

            // Sanitize non-finite input samples before recursive DSP stages so a
            // single NaN/Inf from any client cannot poison filter or reverb state.
            for s in chunk.iter_mut() {
                if !s.is_finite() {
                    *s = 0.0;
                }
            }

            let transitioning = self.bypass_mix != target_mix;
            if transitioning {
                self.dry_scratch[..chunk.len()].copy_from_slice(chunk);
            }

            // Tonal/harmonic shaping -> stereo widening -> room ambience -> dynamics
            // -> loudness leveling -> post-FX output stage (Master Gain + Balance).
            self.eq.process_buffer(chunk);
            self.bass_boost.process_buffer(chunk);
            self.clarity.process_buffer(chunk);
            self.surround.process_buffer(chunk);
            self.ambience.process_buffer(chunk);
            self.dynamic_boost.process_buffer(chunk);
            let prior_upward = self.dynamic_boost.current_upward_gain();
            self.volume_leveler.process_buffer(chunk, prior_upward);

            let out_active = (self.master_gain_current - 1.0).abs() > 1e-6
                || (target_master - 1.0).abs() > 1e-6
                || (self.balance_left_current - 1.0).abs() > 1e-6
                || (target_bal_l - 1.0).abs() > 1e-6
                || (self.balance_right_current - 1.0).abs() > 1e-6
                || (target_bal_r - 1.0).abs() > 1e-6;
            if out_active {
                for frame in chunk.as_chunks_mut::<2>().0 {
                    self.master_gain_current +=
                        (target_master - self.master_gain_current) * out_smooth;
                    self.balance_left_current +=
                        (target_bal_l - self.balance_left_current) * out_smooth;
                    self.balance_right_current +=
                        (target_bal_r - self.balance_right_current) * out_smooth;
                    frame[0] *= self.master_gain_current * self.balance_left_current;
                    frame[1] *= self.master_gain_current * self.balance_right_current;
                }
            }

            if transitioning {
                for (i, frame) in chunk.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    if target_mix > self.bypass_mix {
                        self.bypass_mix = (self.bypass_mix + step).min(1.0);
                    } else {
                        self.bypass_mix = (self.bypass_mix - step).max(0.0);
                    }
                    let m = self.bypass_mix;
                    let dry_l = self.dry_scratch[i * 2];
                    let dry_r = self.dry_scratch[i * 2 + 1];
                    frame[0] = dry_l * (1.0 - m) + frame[0] * m;
                    frame[1] = dry_r * (1.0 - m) + frame[1] * m;
                }
            }

            // If we just completed a fade into bypass, clear delay/filter tails so re-enabling is clean.
            if !self.power_on && self.bypass_mix <= 0.0 {
                self.eq.reset_all_states();
                self.clarity.reset_state();
                self.ambience.reset_state();
                self.surround.reset_state();
                self.dynamic_boost.reset_state();
                self.bass_boost.reset_state();
                self.volume_leveler.reset_state();
                self.limiter_peak_env = 0.0;
                self.limiter_hold_rem = 0;
                self.master_gain_current = self.master_gain_lin;
                self.balance_left_current = self.balance_left;
                self.balance_right_current = self.balance_right;
            }

            // Stereo-linked zero-latency peak-hold (15 ms) + smooth release (90 ms) safety limiter.
            // Linear bit-exact passthrough <= 0.990 (-0.087 dBFS); CLIP only fires on true > 0 dBFS overs.
            let mut any_clipped = false;
            let (frames, tail) = chunk.as_chunks_mut::<2>();
            if self.limiter_enabled {
                let hold_samples = self.limiter_hold_samples;
                let rel_beta = self.limiter_release_beta;
                for frame in frames {
                    let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
                    let r = if frame[1].is_finite() { frame[1] } else { 0.0 };
                    let instant_peak = l.abs().max(r.abs());
                    if instant_peak > 1.0 {
                        any_clipped = true;
                    }
                    if instant_peak >= self.limiter_peak_env {
                        self.limiter_peak_env = instant_peak;
                        self.limiter_hold_rem = hold_samples;
                    } else if self.limiter_hold_rem > 0 {
                        self.limiter_hold_rem -= 1;
                    } else {
                        self.limiter_peak_env =
                            (self.limiter_peak_env * rel_beta).max(instant_peak);
                    }
                    if self.limiter_peak_env > LIMITER_KNEE_START {
                        let over = self.limiter_peak_env - LIMITER_KNEE_START;
                        let soft_peak = LIMITER_KNEE_START
                            + LIMITER_KNEE_HEADROOM * (over / LIMITER_KNEE_HEADROOM).tanh();
                        let gr = soft_peak / self.limiter_peak_env;
                        frame[0] = l * gr;
                        frame[1] = r * gr;
                    } else {
                        frame[0] = l;
                        frame[1] = r;
                    }
                }
                if !self.limiter_peak_env.is_finite() || self.limiter_peak_env < 1.0e-24 {
                    self.limiter_peak_env = 0.0;
                    self.limiter_hold_rem = 0;
                }
            } else {
                for frame in frames {
                    for s in frame.iter_mut() {
                        if !s.is_finite() {
                            *s = 0.0;
                            continue;
                        }
                        if s.abs() > 1.0 {
                            any_clipped = true;
                        }
                    }
                }
            }
            for s in tail {
                if !s.is_finite() {
                    *s = 0.0;
                }
            }
            if any_clipped {
                self.clipped.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::analyzer::SpectrumAnalyzer;
    use crate::presets::factory_presets;

    fn sine_stereo(freq: f32, sr: f32, frames: usize, amp: f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = (2.0 * std::f32::consts::PI * freq * i as f32 / sr).sin() * amp;
            out.push(s);
            out.push(s);
        }
        out
    }

    fn rms(buf: &[f32]) -> f32 {
        let sum: f32 = buf.iter().map(|x| x * x).sum();
        (sum / buf.len().max(1) as f32).sqrt()
    }

    #[test]
    fn bypass_is_passthrough() {
        let mut dsp = DspEngine::new(48_000.0);
        dsp.apply_command(DspCommand::SetPower(false));
        dsp.apply_command(DspCommand::SetEqBandGain {
            band: 0,
            boost_db: 12.0,
        });
        dsp.apply_command(DspCommand::SetEffect {
            kind: EffectKind::BassBoost,
            value: 10.0,
            enabled: true,
        });

        let orig = sine_stereo(440.0, 48_000.0, 1024, 0.35);
        let mut buf = orig.clone();
        dsp.process_stereo_interleaved(&mut buf);
        for (a, b) in orig.iter().zip(buf.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn parametric_eq_boost_and_cut_affect_target_frequency() {
        let mut dsp_boost = DspEngine::new(48_000.0);
        dsp_boost.apply_command(DspCommand::SetEqBandFreq {
            band: 5,
            freq_hz: 1000.0,
        });
        dsp_boost.apply_command(DspCommand::SetEqBandGain {
            band: 5,
            boost_db: 12.0,
        });

        let mut dsp_cut = DspEngine::new(48_000.0);
        dsp_cut.apply_command(DspCommand::SetEqBandFreq {
            band: 5,
            freq_hz: 1000.0,
        });
        dsp_cut.apply_command(DspCommand::SetEqBandGain {
            band: 5,
            boost_db: -12.0,
        });

        let mut b_boost = sine_stereo(1000.0, 48_000.0, 4096, 0.2);
        let mut b_cut = b_boost.clone();
        dsp_boost.process_stereo_interleaved(&mut b_boost);
        dsp_cut.process_stereo_interleaved(&mut b_cut);

        let r_boost = rms(&b_boost[2048..]);
        let r_cut = rms(&b_cut[2048..]);
        assert!(
            r_boost > r_cut * 3.0,
            "expected boost RMS ({r_boost}) >> cut RMS ({r_cut})"
        );
    }

    #[test]
    fn all_factory_presets_and_effects_remain_finite_and_bounded() {
        let presets = factory_presets();
        assert_eq!(presets.len(), 15);

        for &sr in &[44_100.0_f32, 48_000.0, 96_000.0, 192_000.0] {
            for preset in &presets {
                let mut remapped = preset.clone();
                if (sr - 48_000.0).abs() < 1.0 {
                    for bands in [5, 10, 15, 20, 31] {
                        remapped.set_num_bands_remapped(bands);
                        assert_eq!(remapped.band_freqs.len(), bands);
                        assert_eq!(remapped.band_gains.len(), bands);
                    }
                }
                let mut dsp = DspEngine::new(sr);
                dsp.apply_command(DspCommand::ApplyPreset(preset.to_rt_payload()));
                let mut buf = sine_stereo(120.0, sr, 2048, 0.25);
                dsp.process_stereo_interleaved(&mut buf);
                for s in buf {
                    assert!(s.is_finite(), "non-finite in '{}' at {sr} Hz", preset.name);
                    assert!(
                        s.abs() <= 2.0,
                        "out-of-range {s} in '{}' at {sr} Hz",
                        preset.name
                    );
                }
            }
        }
    }

    #[test]
    fn spectrum_analyzer_tracks_1khz_tone() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(8192);
        let tone = sine_stereo(1000.0, 48_000.0, 4096, 0.5);
        for frame in tone.as_chunks::<2>().0 {
            let _ = tx.push(frame[0]);
        }
        let mut analyzer = SpectrumAnalyzer::new(48_000.0);
        for _ in 0..8 {
            analyzer.update_from_ring(&mut rx, true);
        }
        let bands = analyzer.bands();
        assert!(
            bands[5] > bands[0],
            "1kHz band ({}) should exceed 31.5Hz band ({})",
            bands[5],
            bands[0]
        );
        assert!(
            bands[5] > 0.1,
            "expected visible 1kHz spectrum response, got {}",
            bands[5]
        );
    }

    #[test]
    fn spectrum_analyzer_does_not_dip_on_empty_frames_between_quanta() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(8192);
        let tone = sine_stereo(1000.0, 48_000.0, 4096, 0.5);
        for frame in tone.as_chunks::<2>().0 {
            let _ = tx.push(frame[0]);
        }
        let mut analyzer = SpectrumAnalyzer::new(48_000.0);
        analyzer.update_from_ring_with_dt(&mut rx, true, 1.0 / 60.0);
        let after_audio = analyzer.bands()[5];

        analyzer.update_from_ring_with_dt(&mut rx, true, 1.0 / 60.0);
        let after_gap = analyzer.bands()[5];
        assert!(
            after_gap >= after_audio,
            "bar dipped on empty 16.6ms gap frame ({after_gap} < {after_audio})"
        );
    }

    #[test]
    fn all_effects_remain_finite_across_sample_rates() {
        let presets = crate::presets::factory_presets();
        let active_preset = &presets[0];
        for &sr in &[44_100.0_f32, 48_000.0, 96_000.0, 192_000.0] {
            let mut dsp = DspEngine::new(sr);
            dsp.apply_command(DspCommand::ApplyPreset(active_preset.to_rt_payload()));
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::Ambience,
                value: 8.5,
                enabled: true,
            });
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::Clarity,
                value: 7.5,
                enabled: true,
            });
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::Surround,
                value: 8.0,
                enabled: true,
            });
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::DynamicBoost,
                value: 8.0,
                enabled: true,
            });
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::BassBoost,
                value: 8.0,
                enabled: true,
            });
            let mut buf = sine_stereo(440.0, sr, 2048, 0.25);
            dsp.process_stereo_interleaved(&mut buf);
            for s in &buf {
                assert!(s.is_finite(), "non-finite sample at {sr} Hz");
                assert!(s.abs() <= 2.0, "out-of-range sample {s} at {sr} Hz");
            }
        }
    }

    #[test]
    fn post_fx_balance_and_volume_leveling_work() {
        // Even with maximum Surround + Ambience enabled, post-FX Balance must isolate channels cleanly.
        let run_fx = |balance_db: f32| -> f32 {
            let mut dsp = DspEngine::new(48_000.0);
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::Surround,
                value: 10.0,
                enabled: true,
            });
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::Ambience,
                value: 10.0,
                enabled: true,
            });
            dsp.apply_command(DspCommand::SetBalance(balance_db));
            let mut buf = sine_stereo(1000.0, 48_000.0, 8192, 0.35);
            dsp.process_stereo_interleaved(&mut buf);
            let tail = &buf[8192..];
            let l_rms = (tail.iter().step_by(2).map(|x| x * x).sum::<f32>()
                / (tail.len() / 2) as f32)
                .sqrt();
            let r_rms = (tail.iter().skip(1).step_by(2).map(|x| x * x).sum::<f32>()
                / (tail.len() / 2) as f32)
                .sqrt();
            20.0 * (r_rms / l_rms.max(1e-9)).log10()
        };
        let bal_delta_db = run_fx(-20.0) - run_fx(0.0);
        assert!(
            (bal_delta_db - (-20.0)).abs() < 0.05,
            "expected exact -20 dB post-FX balance delta under Surround+Ambience, got {bal_delta_db:.2} dB"
        );

        // Master Gain must remain post-FX and unaffected by DynamicBoost / VolumeLeveling auto-makeup.
        let mut dsp_ref = DspEngine::new(48_000.0);
        dsp_ref.apply_command(DspCommand::SetEffect {
            kind: EffectKind::DynamicBoost,
            value: 8.0,
            enabled: true,
        });
        dsp_ref.apply_command(DspCommand::SetVolumeLeveling(2.0));
        let mut dsp_cut = DspEngine::new(48_000.0);
        dsp_cut.apply_command(DspCommand::SetEffect {
            kind: EffectKind::DynamicBoost,
            value: 8.0,
            enabled: true,
        });
        dsp_cut.apply_command(DspCommand::SetVolumeLeveling(2.0));
        dsp_cut.apply_command(DspCommand::SetMasterGain(-6.0));
        let mut b_ref = sine_stereo(1000.0, 48_000.0, 24_000, 0.15);
        let mut b_cut = b_ref.clone();
        dsp_ref.process_stereo_interleaved(&mut b_ref);
        dsp_cut.process_stereo_interleaved(&mut b_cut);
        let master_delta_db = 20.0 * (rms(&b_cut[24_000..]) / rms(&b_ref[24_000..])).log10();
        assert!(
            (master_delta_db - (-6.0)).abs() < 0.15,
            "post-FX Master Gain -6 dB should not be fought by dynamics, got {master_delta_db:.2} dB"
        );

        // Volume leveling < 0.05 must be completely off (no stealth attenuation).
        let mut dsp_off = DspEngine::new(48_000.0);
        dsp_off.apply_command(DspCommand::SetVolumeLeveling(0.04));
        let orig = sine_stereo(1000.0, 48_000.0, 4096, 0.25);
        let mut off_buf = orig.clone();
        dsp_off.process_stereo_interleaved(&mut off_buf);
        assert!(
            (rms(&off_buf[2048..]) - rms(&orig[2048..])).abs() < 1e-4,
            "volume_leveling < 0.05 must pass audio at unity"
        );

        // Volume leveling at 1.0 must lift quiet audio upward, and 2.0 must attenuate hot audio downward.
        let mut dsp_lvl = DspEngine::new(48_000.0);
        dsp_lvl.apply_command(DspCommand::SetVolumeLeveling(1.0));
        let quiet_in = sine_stereo(1000.0, 48_000.0, 48_000, 0.05);
        let mut quiet_out = quiet_in.clone();
        dsp_lvl.process_stereo_interleaved(&mut quiet_out);
        assert!(quiet_out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(
            rms(&quiet_out[48_000..]) > rms(&quiet_in[48_000..]) * 1.4,
            "volume_leveling = 1.0 should boost quiet -26 dBFS audio"
        );

        let mut dsp_hot = DspEngine::new(48_000.0);
        dsp_hot.apply_command(DspCommand::SetVolumeLeveling(2.0));
        let hot_in = sine_stereo(1000.0, 48_000.0, 48_000, 0.70);
        let mut hot_out = hot_in.clone();
        dsp_hot.process_stereo_interleaved(&mut hot_out);
        assert!(
            rms(&hot_out[48_000..]) < rms(&hot_in[48_000..]) * 0.75,
            "volume_leveling = 2.0 should attenuate hot -6 dBFS audio"
        );
    }

    #[test]
    fn nan_and_inf_inputs_do_not_poison_dsp_state() {
        let mut dsp = DspEngine::new(48_000.0);
        dsp.apply_command(DspCommand::ApplyPreset(
            factory_presets()[1].to_rt_payload(),
        ));
        dsp.apply_command(DspCommand::SetVolumeLeveling(2.0));

        let mut poison = vec![0.1, -0.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.2];
        dsp.process_stereo_interleaved(&mut poison);
        assert!(poison.iter().all(|s| s.is_finite()));

        let mut clean = sine_stereo(1000.0, 48_000.0, 1024, 0.25);
        dsp.process_stereo_interleaved(&mut clean);
        assert!(clean.iter().all(|s| s.is_finite()));
        assert!(
            rms(&clean[512..]) > 0.05,
            "DSP state must remain alive after non-finite input"
        );
    }

    #[test]
    fn bypass_crossfade_completes_cleanly_across_multiple_chunks() {
        let mut dsp = DspEngine::new(48_000.0);
        dsp.apply_command(DspCommand::SetMasterGain(12.0));
        let mut warmup = sine_stereo(440.0, 48_000.0, 256, 0.1);
        dsp.process_stereo_interleaved(&mut warmup);

        dsp.apply_command(DspCommand::SetPower(false));
        let orig = sine_stereo(440.0, 48_000.0, 8192, 0.1);
        let mut buf = orig.clone();
        dsp.process_stereo_interleaved(&mut buf);

        for (a, b) in orig[8192..].iter().zip(buf[8192..].iter()) {
            assert!((a - b).abs() < 1e-6, "expected dry passthrough after fade");
        }
    }

    #[test]
    fn bypass_tiny_residual_mix_does_not_leak_wet_audio() {
        let mut dsp = DspEngine::new(48_000.0);
        dsp.apply_command(DspCommand::SetMasterGain(12.0));
        dsp.power_on = false;
        dsp.bypass_mix = 5e-5;

        let orig = sine_stereo(440.0, 48_000.0, 512, 0.1);
        let mut buf = orig.clone();
        dsp.process_stereo_interleaved(&mut buf);
        for (a, b) in orig.iter().zip(buf.iter()) {
            assert!(
                (a - b).abs() < 1e-3,
                "tiny residual bypass_mix must not output 100% wet audio"
            );
        }
    }

    #[test]
    fn evaluate_eq_response_matches_graphic_eq_rms() {
        let sr = 48_000.0_f32;
        let freqs = biquad::FREQS_10;
        let gains = [4.0, 2.0, -3.0, 0.0, 1.5, 5.0, -2.5, 3.0, -1.0, 2.0];
        let test_freqs = [63.0_f32, 125.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];
        let predicted = biquad::evaluate_eq_response_db(sr, &freqs, &gains, 1.0, &test_freqs);

        for (&f, &expected_db) in test_freqs.iter().zip(predicted.iter()) {
            let mut eq = GraphicEq::new(sr);
            for (i, &g) in gains.iter().enumerate() {
                eq.set_band_boost(i, g);
            }
            let input = sine_stereo(f, sr, 12_000, 0.2);
            let mut out = input.clone();
            eq.process_buffer(&mut out);

            let in_rms = rms(&input[8_000..]);
            let out_rms = rms(&out[8_000..]);
            let measured_db = 20.0 * (out_rms / in_rms).log10();
            assert!(
                (measured_db - expected_db).abs() <= 0.2,
                "EQ mismatch at {f} Hz: predicted {expected_db:.3} dB, measured {measured_db:.3} dB"
            );
        }
    }

    #[test]
    fn surround_effect_is_100_percent_mono_compatible() {
        let sr = 48_000.0_f32;
        let mut surround = SurroundEffect::new(sr);
        surround.set_value(8.0, true);

        for &freq in &[60.0_f32, 150.0, 440.0, 2000.0, 8000.0] {
            surround.reset_state();
            let frames = 2048;
            let mut buf = Vec::with_capacity(frames * 2);
            let mut orig_mid = Vec::with_capacity(frames);
            for i in 0..frames {
                let l = (2.0 * std::f32::consts::PI * freq * i as f32 / sr).sin() * 0.4;
                let r = (2.0 * std::f32::consts::PI * (freq * 1.13) * i as f32 / sr).cos() * 0.3;
                buf.push(l);
                buf.push(r);
                orig_mid.push(0.5 * (l + r));
            }
            surround.process_buffer(&mut buf);
            for (i, frame) in buf.as_chunks::<2>().0.iter().enumerate() {
                let out_mid = 0.5 * (frame[0] + frame[1]);
                assert!(
                    (out_mid - orig_mid[i]).abs() < 1e-5,
                    "mono sum diverged at {freq} Hz frame {i}: got {out_mid}, expected {}",
                    orig_mid[i]
                );
            }
        }
    }

    #[test]
    fn dynamic_boost_ceiling_stays_below_clip_threshold() {
        for &sr in &[44_100.0_f32, 48_000.0, 96_000.0, 192_000.0] {
            let mut dsp = DspEngine::new(sr);
            dsp.apply_command(DspCommand::SetEffect {
                kind: EffectKind::DynamicBoost,
                value: 10.0,
                enabled: true,
            });
            let mut buf = sine_stereo(440.0, sr, 4096, 0.9);
            dsp.process_stereo_interleaved(&mut buf);

            let peak = buf.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
            assert!(
                peak < 0.98,
                "DynamicBoost peak {peak} reached clip threshold at {sr} Hz"
            );
            assert!(
                !dsp.clipped.load(Ordering::Relaxed),
                "DynamicBoost triggered false CLIP indicator at {sr} Hz"
            );
        }
    }

    #[test]
    fn dynamic_boost_noise_gate_and_transient_step_behave_cleanly() {
        let sr = 48_000.0_f32;
        let mut dsp = DspEngine::new(sr);
        dsp.apply_command(DspCommand::SetEffect {
            kind: EffectKind::DynamicBoost,
            value: 10.0,
            enabled: true,
        });

        let mut hiss = sine_stereo(1000.0, sr, 8192, 0.0005);
        dsp.process_stereo_interleaved(&mut hiss);
        let hiss_peak = hiss[4096..].iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(
            hiss_peak <= 0.0006,
            "noise-floor gate pumped -66 dBFS signal to {hiss_peak}"
        );

        let mut quiet = sine_stereo(440.0, sr, 12_000, 0.05);
        dsp.process_stereo_interleaved(&mut quiet);
        let mut loud = sine_stereo(440.0, sr, 4096, 0.85);
        dsp.process_stereo_interleaved(&mut loud);
        let loud_peak = loud.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(
            loud_peak < 0.98,
            "quiet-to-loud transient step overshot ceiling: {loud_peak}"
        );
        assert!(
            !dsp.clipped.load(Ordering::Relaxed),
            "quiet-to-loud transient step triggered false CLIP"
        );
    }

    #[test]
    fn biquad_design_handles_tiny_sample_rate_without_panicking() {
        let c = biquad::design_peaking_eq(10.0, 1000.0, 6.0, 1.4);
        assert!(!c.active);
    }

    #[test]
    fn spectrum_analyzer_survives_nan_samples_without_freezing() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(8192);
        let _ = tx.push(f32::NAN);
        let _ = tx.push(f32::INFINITY);
        let tone = sine_stereo(1000.0, 48_000.0, 4096, 0.5);
        for frame in tone.as_chunks::<2>().0 {
            let _ = tx.push(frame[0]);
        }
        let mut analyzer = SpectrumAnalyzer::new(48_000.0);
        for _ in 0..8 {
            analyzer.update_from_ring(&mut rx, true);
        }
        assert!(analyzer.bands().iter().all(|b| b.is_finite()));
        assert!(analyzer.bands()[5] > 0.1);
    }

    fn goertzel_amp(mono: &[f32], freq_hz: f32, sr: f32) -> f32 {
        let n = mono.len() as f64;
        let w = 2.0 * std::f64::consts::PI * freq_hz as f64 / sr as f64;
        let (mut re, mut im) = (0.0_f64, 0.0_f64);
        let mut win_sum = 0.0_f64;
        for (i, &x) in mono.iter().enumerate() {
            let win = 0.5 * (1.0 - (2.0 * std::f64::consts::PI * i as f64 / (n - 1.0)).cos());
            let xw = x as f64 * win;
            let phase = w * i as f64;
            re += xw * phase.cos();
            im -= xw * phase.sin();
            win_sum += win;
        }
        (2.0 * (re * re + im * im).sqrt() / win_sum.max(1.0)) as f32
    }

    fn pink_noise_stereo(frames: usize, target_rms: f32) -> Vec<f32> {
        let mut seed: u64 = 0x5EED_CAFE_1234_5678;
        let mut next_white = || -> f64 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let u = ((seed >> 11) as f64) * (1.0 / ((1u64 << 53) as f64));
            u * 2.0 - 1.0
        };
        let mut b_l = [0.0_f64; 7];
        let mut b_r = [0.0_f64; 7];
        let mut out = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            // Partially correlated stereo pink noise (0.65 correlation, realistic music width).
            let common = next_white();
            let wl = 0.80 * common + 0.60 * next_white();
            let wr = 0.80 * common + 0.60 * next_white();
            for (b, w) in [(&mut b_l, wl), (&mut b_r, wr)] {
                b[0] = 0.99886 * b[0] + w * 0.0555179;
                b[1] = 0.99332 * b[1] + w * 0.0750759;
                b[2] = 0.96900 * b[2] + w * 0.1538520;
                b[3] = 0.86650 * b[3] + w * 0.3104856;
                b[4] = 0.55000 * b[4] + w * 0.5329522;
                b[5] = -0.7616 * b[5] - w * 0.0168980;
                let pink = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
                b[6] = w * 0.115926;
                out.push(pink as f32);
            }
        }
        let cur_rms = rms(&out).max(1e-6);
        let scale = target_rms / cur_rms;
        for s in &mut out {
            *s *= scale;
        }
        out
    }

    /// ITU-R BS.1770-4 K-weighted loudness (LUFS) at 48 kHz.
    fn k_weighted_lufs_48k(stereo: &[f32]) -> f32 {
        // Stage 1: pre-filter high shelf (+4 dB @ 1681 Hz)
        let (b0_1, b1_1, b2_1, a1_1, a2_1) = (
            1.53512485958697_f64,
            -2.69169618940638,
            1.19839281085285,
            -1.69065929318241,
            0.73248077421585,
        );
        // Stage 2: RLB high-pass (38 Hz)
        let (b0_2, b1_2, b2_2, a1_2, a2_2) =
            (1.0_f64, -2.0, 1.0, -1.99004745483398, 0.99007225036621);
        let mut s1 = [[0.0_f64; 2]; 2];
        let mut s2 = [[0.0_f64; 2]; 2];
        let mut sum_sq = 0.0_f64;
        let frames = stereo.len() / 2;
        for frame in stereo.as_chunks::<2>().0 {
            for ch in 0..2 {
                let x = frame[ch] as f64;
                let y1 = b0_1 * x + s1[ch][0];
                s1[ch][0] = b1_1 * x - a1_1 * y1 + s1[ch][1];
                s1[ch][1] = b2_1 * x - a2_1 * y1;

                let y2 = b0_2 * y1 + s2[ch][0];
                s2[ch][0] = b1_2 * y1 - a1_2 * y2 + s2[ch][1];
                s2[ch][1] = b2_2 * y1 - a2_2 * y2;
                sum_sq += y2 * y2;
            }
        }
        let mean_sq = (sum_sq / frames.max(1) as f64).max(1e-18);
        (-0.691 + 10.0 * mean_sq.log10()) as f32
    }

    #[test]
    fn flat_passes_near_full_scale_master_without_false_clip() {
        let sr = 48_000.0_f32;
        let mut dsp = DspEngine::new(sr);
        let flat = factory_presets()
            .into_iter()
            .find(|p| p.name == "Flat")
            .unwrap();
        dsp.apply_command(DspCommand::ApplyPreset(flat.to_rt_payload()));

        // -0.1 dBFS (~0.9885) commercial master must pass untouched without CLIP.
        let orig = sine_stereo(1000.0, sr, 4096, 0.9885);
        let mut buf = orig.clone();
        dsp.process_stereo_interleaved(&mut buf);
        assert!(
            !dsp.clipped.load(Ordering::Relaxed),
            "Flat preset tripped false CLIP on -0.1 dBFS audio"
        );
        for (a, b) in orig.iter().zip(buf.iter()) {
            assert!(
                (a - b).abs() < 1e-6,
                "Flat altered -0.1 dBFS sample: {a} -> {b}"
            );
        }

        // True digital over (> 0 dBFS) must be soft-limited < 1.0 and trip CLIP.
        let mut hot = sine_stereo(1000.0, sr, 1024, 1.15);
        dsp.process_stereo_interleaved(&mut hot);
        assert!(dsp.clipped.load(Ordering::Relaxed));
        assert!(hot.iter().all(|&s| s.abs() < 1.0));
    }

    #[test]
    fn clickless_transitions_across_eq_effects_presets_and_bypass() {
        let sr = 48_000.0_f32;
        let mut dsp = DspEngine::new(sr);
        let presets = factory_presets();
        let music = presets
            .iter()
            .find(|p| p.name == "Music")
            .unwrap()
            .to_rt_payload();
        let flat = presets
            .iter()
            .find(|p| p.name == "Flat")
            .unwrap()
            .to_rt_payload();
        let night = presets
            .iter()
            .find(|p| p.name == "Night Mode")
            .unwrap()
            .to_rt_payload();

        let mut phase = 0usize;
        let mut prev_l = 0.0_f32;
        let mut max_step = 0.0_f32;
        let mut run_block = |engine: &mut DspEngine, frames: usize, check_clicks: bool| {
            let mut buf = Vec::with_capacity(frames * 2);
            for _ in 0..frames {
                let t = phase as f32 / sr;
                let l = 0.18 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
                    + 0.12 * (2.0 * std::f32::consts::PI * 63.0 * t).sin();
                let r = 0.18 * (2.0 * std::f32::consts::PI * 220.0 * t + 0.4).sin()
                    + 0.12 * (2.0 * std::f32::consts::PI * 63.0 * t).sin();
                buf.push(l);
                buf.push(r);
                phase += 1;
            }
            engine.process_stereo_interleaved(&mut buf);
            for frame in buf.as_chunks::<2>().0 {
                if check_clicks {
                    max_step = max_step.max((frame[0] - prev_l).abs());
                }
                prev_l = frame[0];
            }
        };

        // Prime steady state
        dsp.apply_command(DspCommand::ApplyPreset(music));
        run_block(&mut dsp, 4096, false);

        // Toggle EQ off/on with strong low-band boost
        dsp.apply_command(DspCommand::SetEqBandGain {
            band: 1,
            boost_db: 10.0,
        });
        run_block(&mut dsp, 2048, true);
        dsp.apply_command(DspCommand::SetEqOn(false));
        run_block(&mut dsp, 4096, true);
        dsp.apply_command(DspCommand::SetEqOn(true));
        run_block(&mut dsp, 2048, true);

        // Toggle every effect off and on
        for kind in EffectKind::ALL {
            dsp.apply_command(DspCommand::SetEffect {
                kind,
                value: 8.0,
                enabled: true,
            });
            run_block(&mut dsp, 2048, true);
            dsp.apply_command(DspCommand::SetEffect {
                kind,
                value: 0.0,
                enabled: false,
            });
            run_block(&mut dsp, 3072, true);
        }

        // Preset switches and power bypass crossfade
        dsp.apply_command(DspCommand::ApplyPreset(flat));
        run_block(&mut dsp, 2048, true);
        dsp.apply_command(DspCommand::ApplyPreset(night));
        run_block(&mut dsp, 2048, true);
        dsp.apply_command(DspCommand::SetPower(false));
        run_block(&mut dsp, 2048, true);
        dsp.apply_command(DspCommand::SetPower(true));
        run_block(&mut dsp, 2048, true);

        // Input natural max derivative is ~0.015/sample; a click/dropout jump would be > 0.15.
        assert!(
            max_step < 0.08,
            "detected audible click/discontinuity during DSP transition: max |dy| = {max_step:.4}"
        );
    }

    #[test]
    fn clarity_and_bass_boost_harmonics_are_alias_free_and_phase_coherent() {
        // Clarity @ 44.1 kHz: 4 kHz tone excites 8 kHz (H2) + 12 kHz (H3) with zero aliasing < 2 kHz,
        // and 11 kHz hi-hat energy does not alias H3 (33 kHz -> 11.1 kHz) or H5/H6 into the band.
        let sr_44 = 44_100.0_f32;
        let mut clarity = ClarityEffect::new(sr_44);
        clarity.set_value(10.0, true);
        let mut buf = sine_stereo(4000.0, sr_44, 8192, 0.35);
        clarity.process_buffer(&mut buf);
        let mono: Vec<f32> = buf[8192..].iter().step_by(2).copied().collect();
        let h2 = goertzel_amp(&mono, 8000.0, sr_44);
        let h3 = goertzel_amp(&mono, 12000.0, sr_44);
        let alias_1k = goertzel_amp(&mono, 1000.0, sr_44);
        assert!(h2 > 0.005, "expected Clarity H2 @ 8 kHz, got {h2}");
        assert!(h3 > 0.001, "expected Clarity H3 @ 12 kHz, got {h3}");
        assert!(
            alias_1k < 1e-4,
            "Clarity leaked low-band alias/IMD @ 1 kHz: {alias_1k}"
        );

        // Peak-hold headroom prevents H6/H7 cycle-clipping aliasing on a 5 kHz tone @ 44.1 kHz.
        clarity.reset_state();
        let mut buf5k = sine_stereo(5000.0, sr_44, 8192, 0.35);
        clarity.process_buffer(&mut buf5k);
        let mono5k: Vec<f32> = buf5k[8192..].iter().step_by(2).copied().collect();
        let alias_h7 = goertzel_amp(&mono5k, 9100.0, sr_44); // 7*5000 = 35000 -> 9100 Hz
        assert!(
            alias_h7 < 2e-4,
            "Clarity leaked H7 cycle-clip alias @ 9.1 kHz: {alias_h7}"
        );

        // 4th-order pre-LPF suppresses 11 kHz cymbal energy so H3 (33 kHz -> 11.1 kHz) stays negligible.
        clarity.reset_state();
        let mut buf11k = sine_stereo(10_500.0, sr_44, 8192, 0.35);
        clarity.process_buffer(&mut buf11k);
        let mono11k: Vec<f32> = buf11k[8192..].iter().step_by(2).copied().collect();
        let alias_h3 = goertzel_amp(&mono11k, 12_600.0, sr_44); // 3*10500 = 31500 -> 12600 Hz
        assert!(
            alias_h3 < 1.5e-3,
            "Clarity leaked 10.5 kHz H3 ultrasonic alias @ 12.6 kHz: {alias_h3}"
        );

        // Low sample rate (16 kHz VoIP/HFP) disables Clarity exciter to prevent Nyquist aliasing.
        let mut clarity16 = ClarityEffect::new(16_000.0);
        clarity16.set_value(10.0, true);
        let mut buf16 = sine_stereo(3500.0, 16_000.0, 4096, 0.35);
        clarity16.process_buffer(&mut buf16);
        let mono16: Vec<f32> = buf16[4096..].iter().step_by(2).copied().collect();
        let alias_16k = goertzel_amp(&mono16, 5500.0, 16_000.0); // 3*3500 = 10500 -> 5500 Hz
        assert!(
            alias_16k < 1e-4,
            "Clarity aliased at 16 kHz SR @ 5.5 kHz: {alias_16k}"
        );

        // BassBoost @ 48 kHz: 60 Hz generates 120 Hz + 180 Hz upper-bass harmonics,
        // and 160 Hz passes cleanly without any phase-cancellation notch.
        let sr = 48_000.0_f32;
        let mut bass = BassBoostEffect::new(sr);
        bass.set_value(10.0, true);
        let mut sub = sine_stereo(60.0, sr, 12_000, 0.30);
        bass.process_buffer(&mut sub);
        let sub_mono: Vec<f32> = sub[12_000..].iter().step_by(2).copied().collect();
        let fund = goertzel_amp(&sub_mono, 60.0, sr);
        let b_h2 = goertzel_amp(&sub_mono, 120.0, sr);
        let b_h3 = goertzel_amp(&sub_mono, 180.0, sr);
        assert!(
            fund > 0.50,
            "expected BassBoost low-shelf boost @ 60 Hz, got {fund}"
        );
        assert!(b_h2 > 0.005, "expected BassBoost H2 @ 120 Hz, got {b_h2}");
        assert!(b_h3 > 0.002, "expected BassBoost H3 @ 180 Hz, got {b_h3}");

        bass.reset_state();
        let mid_in = sine_stereo(160.0, sr, 8192, 0.25);
        let mut mid_out = mid_in.clone();
        bass.process_buffer(&mut mid_out);
        assert!(
            rms(&mid_out[8192..]) >= rms(&mid_in[8192..]) * 0.98,
            "BassBoost must not create a phase-cancellation notch at 160 Hz"
        );
    }

    #[test]
    fn surround_keeps_sub_bass_mono_tight_and_widens_upper_frequencies() {
        let sr = 48_000.0_f32;
        let mut surround = SurroundEffect::new(sr);
        surround.set_value(10.0, true);

        let make_side = |freq: f32, frames: usize| -> Vec<f32> {
            let mut out = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                let s = (2.0 * std::f32::consts::PI * freq * i as f32 / sr).sin() * 0.25;
                out.push(s);
                out.push(-s);
            }
            out
        };

        let low_in = make_side(50.0, 8192);
        let mut low_out = low_in.clone();
        surround.process_buffer(&mut low_out);
        let low_gain_db = 20.0 * (rms(&low_out[8192..]) / rms(&low_in[8192..])).log10();
        assert!(
            low_gain_db < 0.6,
            "Surround widened 50 Hz sub-bass Side by {low_gain_db:.2} dB (should stay mono-tight)"
        );

        surround.reset_state();
        let hi_in = make_side(1000.0, 8192);
        let mut hi_out = hi_in.clone();
        surround.process_buffer(&mut hi_out);
        let hi_gain_db = 20.0 * (rms(&hi_out[8192..]) / rms(&hi_in[8192..])).log10();
        assert!(
            hi_gain_db > 4.0 && hi_gain_db < 6.0,
            "Surround 1 kHz Side widening should be ~5.3 dB at 10.0, got {hi_gain_db:.2} dB"
        );
    }

    #[test]
    fn spectrum_analyzer_pink_flatness_high_sr_decimation_and_nyquist_mask() {
        // 1. Pink noise flatness across middle 8 octave bands at 48 kHz (streaming 800 samples/frame).
        let pink = pink_noise_stereo(16_000, 0.20);
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(8192);
        let mut an48 = SpectrumAnalyzer::new(48_000.0);
        for chunk in pink.as_chunks::<2>().0.chunks(800) {
            for frame in chunk {
                let _ = tx.push(0.5 * (frame[0] + frame[1]));
            }
            an48.update_from_ring_with_dt(&mut rx, true, 1.0 / 60.0);
        }
        let mid_bands = &an48.bands()[1..9];
        let min_b = mid_bands.iter().copied().fold(f32::MAX, f32::min);
        let max_b = mid_bands.iter().copied().fold(0.0_f32, f32::max);
        assert!(
            min_b > 0.25 && max_b / min_b < 1.35,
            "pink noise spectrum should be flat across octaves: {:?}",
            an48.bands()
        );

        // 2. 192 kHz decimation resolves 31.5 Hz vs 63 Hz cleanly.
        let (mut tx192, mut rx192) = rtrb::RingBuffer::<f32>::new(32_768);
        let tone31 = sine_stereo(31.5, 192_000.0, 32_000, 0.5);
        let mut an192 = SpectrumAnalyzer::new(192_000.0);
        for chunk in tone31.as_chunks::<2>().0.chunks(3200) {
            for frame in chunk {
                let _ = tx192.push(frame[0]);
            }
            an192.update_from_ring_with_dt(&mut rx192, true, 1.0 / 60.0);
        }
        assert!(
            an192.bands()[0] > an192.bands()[1] * 1.4,
            "192 kHz analyzer failed to resolve 31.5 Hz into band 0: {:?}",
            an192.bands()
        );

        // 3. 96 kHz 4th-order Butterworth decimation rejects 44 kHz ultrasonic alias into 4 kHz band.
        let (mut tx96, mut rx96) = rtrb::RingBuffer::<f32>::new(16_384);
        let tone44k = sine_stereo(44_000.0, 96_000.0, 16_000, 0.5);
        let mut an96 = SpectrumAnalyzer::new(96_000.0);
        for chunk in tone44k.as_chunks::<2>().0.chunks(1600) {
            for frame in chunk {
                let _ = tx96.push(frame[0]);
            }
            an96.update_from_ring_with_dt(&mut rx96, true, 1.0 / 60.0);
        }
        assert!(
            an96.bands()[7] < 0.08,
            "96 kHz decimation aliased 44 kHz ultrasonic tone into 4 kHz band: {:?}",
            an96.bands()
        );

        // 4. 16 kHz low SR masks bands above 8 kHz Nyquist cleanly to 0.0.
        let (mut tx16, mut rx16) = rtrb::RingBuffer::<f32>::new(8192);
        let tone4k = sine_stereo(4000.0, 16_000.0, 8000, 0.5);
        let mut an16 = SpectrumAnalyzer::new(16_000.0);
        for chunk in tone4k.as_chunks::<2>().0.chunks(512) {
            for frame in chunk {
                let _ = tx16.push(frame[0]);
            }
            an16.update_from_ring_with_dt(&mut rx16, true, 1.0 / 60.0);
        }
        assert_eq!(an16.bands()[9], 0.0, "16 kHz band must be 0.0 at 16 kHz SR");
    }

    #[test]
    fn all_15_factory_presets_loudness_calibration_and_distinctness() {
        let presets = factory_presets();
        assert_eq!(presets.len(), 15);
        let sr = 48_000.0_f32;
        let pink_norm = pink_noise_stereo(96_000, 0.20); // ~-14 LUFS normal program
        let pink_quiet = pink_noise_stereo(96_000, 0.05); // ~-26 LUFS quiet dialogue
        let pink_loud = pink_noise_stereo(96_000, 0.42); // ~-7.5 LUFS loud burst

        let flat_lufs_norm = k_weighted_lufs_48k(&pink_norm[48_000..]);
        let flat_lufs_quiet = k_weighted_lufs_48k(&pink_quiet[48_000..]);
        let flat_lufs_loud = k_weighted_lufs_48k(&pink_loud[48_000..]);

        let mut signatures: Vec<(String, Vec<f32>)> = Vec::new();
        for p in &presets {
            let mut dsp = DspEngine::new(sr);
            dsp.apply_command(DspCommand::ApplyPreset(p.to_rt_payload()));
            let mut out_norm = pink_norm.clone();
            dsp.process_stereo_interleaved(&mut out_norm);
            let delta_norm = k_weighted_lufs_48k(&out_norm[48_000..]) - flat_lufs_norm;
            let peak_norm = out_norm[48_000..]
                .iter()
                .fold(0.0_f32, |m, &s| m.max(s.abs()));

            let mut dsp_q = DspEngine::new(sr);
            dsp_q.apply_command(DspCommand::ApplyPreset(p.to_rt_payload()));
            let mut out_quiet = pink_quiet.clone();
            dsp_q.process_stereo_interleaved(&mut out_quiet);
            let delta_quiet = k_weighted_lufs_48k(&out_quiet[48_000..]) - flat_lufs_quiet;

            let mut dsp_l = DspEngine::new(sr);
            dsp_l.apply_command(DspCommand::ApplyPreset(p.to_rt_payload()));
            let mut out_loud = pink_loud.clone();
            dsp_l.process_stereo_interleaved(&mut out_loud);
            let delta_loud = k_weighted_lufs_48k(&out_loud[48_000..]) - flat_lufs_loud;

            assert!(
                peak_norm < 0.995,
                "'{}' hit limiter on -14 LUFS pink noise (peak {peak_norm:.3})",
                p.name
            );
            assert!(
                !dsp.clipped.load(Ordering::Relaxed),
                "'{}' tripped CLIP on -14 LUFS pink noise",
                p.name
            );

            match p.name.as_str() {
                "Flat" => assert!(delta_norm.abs() < 0.05),
                "Volume Boost" => {
                    assert!(
                        (2.0..=5.5).contains(&delta_norm),
                        "Volume Boost should be genuinely louder (+2.0..+5.5 LU), got {delta_norm:+.2}"
                    );
                    assert!(
                        delta_quiet >= 7.0,
                        "Volume Boost should strongly lift quiet audio, got {delta_quiet:+.2}"
                    );
                }
                "Night Mode" => {
                    assert!(
                        delta_loud <= -3.5,
                        "Night Mode must tame loud bursts (<= -3.5 LU), got {delta_loud:+.2}"
                    );
                    assert!(
                        delta_quiet - delta_loud >= 4.0,
                        "Night Mode must compress dynamic range (>= 4 dB), got quiet={delta_quiet:+.2} loud={delta_loud:+.2}"
                    );
                }
                _ => {
                    assert!(
                        (-0.8..=0.8).contains(&delta_norm),
                        "'{}' loudness delta {delta_norm:+.2} LU outside tight parity band [-0.8, +0.8]",
                        p.name
                    );
                }
            }

            let mut sig = p.effects.to_vec();
            sig.extend_from_slice(&p.band_gains);
            sig.push(p.master_gain);
            signatures.push((p.name.clone(), sig));
        }

        // Verify all 15 factory presets are meaningfully distinct (no near-clone pairs).
        for i in 0..signatures.len() {
            for j in (i + 1)..signatures.len() {
                let l1: f32 = signatures[i]
                    .1
                    .iter()
                    .zip(signatures[j].1.iter())
                    .map(|(a, b)| (a - b).abs())
                    .sum();
                assert!(
                    l1 >= 5.0,
                    "presets '{}' and '{}' are too similar (L1 distance {l1:.2})",
                    signatures[i].0,
                    signatures[j].0
                );
            }
        }
    }

    #[test]
    fn volume_leveling_smooth_threshold_and_dynamic_boost_coordination() {
        let sr = 48_000.0_f32;
        let norm_in = pink_noise_stereo(48_000, 0.20);

        // Nudging volume_leveling across 0.05 must not produce a sudden -5..-12 dB drop.
        let mut dsp_off = DspEngine::new(sr);
        dsp_off.apply_command(DspCommand::SetVolumeLeveling(0.04));
        let mut out_off = norm_in.clone();
        dsp_off.process_stereo_interleaved(&mut out_off);

        let mut dsp_edge = DspEngine::new(sr);
        dsp_edge.apply_command(DspCommand::SetVolumeLeveling(0.055));
        let mut out_edge = norm_in.clone();
        dsp_edge.process_stereo_interleaved(&mut out_edge);

        let edge_delta_db = 20.0 * (rms(&out_edge[48_000..]) / rms(&out_off[48_000..])).log10();
        assert!(
            edge_delta_db.abs() < 0.5,
            "volume_leveling threshold jump at 0.055 was {edge_delta_db:+.2} dB"
        );

        // Combined DynamicBoost + VolumeLeveling on quiet -35 dBFS audio must stay bounded (no +22 dB stacking).
        let quiet_in = sine_stereo(1000.0, sr, 48_000, 0.018);
        let mut dsp_both = DspEngine::new(sr);
        dsp_both.apply_command(DspCommand::SetEffect {
            kind: EffectKind::DynamicBoost,
            value: 8.0,
            enabled: true,
        });
        dsp_both.apply_command(DspCommand::SetVolumeLeveling(2.0));
        let mut out_both = quiet_in.clone();
        dsp_both.process_stereo_interleaved(&mut out_both);
        let combined_db = 20.0 * (rms(&out_both[48_000..]) / rms(&quiet_in[48_000..])).log10();
        assert!(
            combined_db <= 13.0,
            "DynamicBoost + VolumeLeveling stacked excessive upward gain: {combined_db:+.2} dB"
        );
    }

    #[test]
    fn post_master_limiter_stereo_link_and_low_sr_eq_and_bypass_snap() {
        let sr = 48_000.0_f32;
        // 1. Asymmetric digital over (L = 1.4, R = 0.7) preserves exact 2:1 stereo image ratio.
        let mut dsp = DspEngine::new(sr);
        let mut asym = Vec::with_capacity(2048 * 2);
        for i in 0..2048 {
            let s = (2.0 * std::f32::consts::PI * 100.0 * i as f32 / sr).sin();
            asym.push(1.4 * s);
            asym.push(0.7 * s);
        }
        dsp.process_stereo_interleaved(&mut asym);
        assert!(dsp.clipped.load(Ordering::Relaxed));
        assert!(asym.iter().all(|&s| s.abs() < 1.0));
        let l_rms = rms(&asym[2048..].iter().step_by(2).copied().collect::<Vec<_>>());
        let r_rms = rms(&asym[2048..]
            .iter()
            .skip(1)
            .step_by(2)
            .copied()
            .collect::<Vec<_>>());
        assert!(
            ((l_rms / r_rms) - 2.0).abs() < 0.01,
            "post-master limiter shifted stereo L/R balance: ratio = {:.4}",
            l_rms / r_rms
        );

        // 2. 8 kHz SR bypasses above-Nyquist peaking bands instead of piling them at 3.6 kHz.
        let mut eq8 = GraphicEq::new(8000.0);
        eq8.set_band_boost(7, 6.0); // 4 kHz (>= 0.48 * 8000 = 3840)
        eq8.set_band_boost(8, 6.0); // 8 kHz
        eq8.set_band_boost(9, 6.0); // 16 kHz
        let tone = sine_stereo(3500.0, 8000.0, 4096, 0.25);
        let mut out8 = tone.clone();
        eq8.process_buffer(&mut out8);
        let gain8_db = 20.0 * (rms(&out8[4096..]) / rms(&tone[4096..])).log10();
        assert!(
            gain8_db.abs() < 0.1,
            "above-Nyquist bands piled up at 8 kHz SR: {gain8_db:+.2} dB"
        );

        // 3. Switching band count 10 -> 31 -> 5 mid-stream is clickless.
        let mut dsp_bc = DspEngine::new(sr);
        let mut p10 = factory_presets()[1].clone();
        let mut p31 = p10.clone();
        p31.set_num_bands_remapped(31);
        let mut p5 = p10.clone();
        p5.set_num_bands_remapped(5);
        p10.band_gains[1] = 8.0;

        let mut phase = 0usize;
        let mut prev_l = 0.0_f32;
        let mut max_step = 0.0_f32;
        let mut run = |eng: &mut DspEngine, check: bool| {
            let mut b = Vec::with_capacity(2048 * 2);
            for _ in 0..2048 {
                let s = 0.2 * (2.0 * std::f32::consts::PI * 120.0 * phase as f32 / sr).sin();
                b.push(s);
                b.push(s);
                phase += 1;
            }
            eng.process_stereo_interleaved(&mut b);
            for f in b.as_chunks::<2>().0 {
                if check {
                    max_step = max_step.max((f[0] - prev_l).abs());
                }
                prev_l = f[0];
            }
        };
        dsp_bc.apply_command(DspCommand::ApplyPreset(p10.to_rt_payload()));
        run(&mut dsp_bc, false);
        dsp_bc.apply_command(DspCommand::ApplyPreset(p31.to_rt_payload()));
        run(&mut dsp_bc, true);
        dsp_bc.apply_command(DspCommand::ApplyPreset(p5.to_rt_payload()));
        run(&mut dsp_bc, true);
        assert!(
            max_step < 0.08,
            "band-count switch produced click: max |dy| = {max_step:.4}"
        );

        // 4. Preset change while bypassed snaps cleanly without leaking old +12 dB gain on un-bypass.
        let mut dsp_bp = DspEngine::new(sr);
        dsp_bp.apply_command(DspCommand::SetMasterGain(12.0));
        let mut warm = sine_stereo(440.0, sr, 1024, 0.2);
        dsp_bp.process_stereo_interleaved(&mut warm);
        dsp_bp.apply_command(DspCommand::SetPower(false));
        let mut fade = sine_stereo(440.0, sr, 2048, 0.2);
        dsp_bp.process_stereo_interleaved(&mut fade);
        let flat = factory_presets()
            .into_iter()
            .find(|p| p.name == "Flat")
            .unwrap()
            .to_rt_payload();
        dsp_bp.apply_command(DspCommand::ApplyPreset(flat));
        dsp_bp.apply_command(DspCommand::SetPower(true));
        let mut resume = sine_stereo(440.0, sr, 2048, 0.2);
        dsp_bp.process_stereo_interleaved(&mut resume);
        let resume_peak = resume.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(
            resume_peak < 0.21,
            "bypassed preset switch leaked old +12 dB gain on un-bypass: peak = {resume_peak:.3}"
        );
    }
}
