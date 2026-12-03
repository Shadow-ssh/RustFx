//! Original real-time DSP effects for RustFx (Clarity, Bass Boost, Surround Sound,
//! Ambience, Dynamic Boost, and Volume Leveling).
//!
//! Strictly real-time safe: zero heap allocations on the audio thread, no mutexes,
//! NaN/Inf protection, clickless parameter/bypass transitions, and denormal flushing.

use std::f64::consts::PI as PI_F64;

use super::biquad::{
    BiquadSection, EFFECT_MAX, EFFECT_MIN, ParametricCoeffs, VOLUME_LEVELING_MAX,
    VOLUME_LEVELING_MIN, VOLUME_LEVELING_OFF_THRESHOLD, design_high_shelf, design_highpass,
    design_low_shelf, design_lowpass, smooth_alpha_secs, valid_sample_rate,
};

const TWO_PI_F64: f64 = 2.0 * PI_F64;
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// 4th-order Butterworth cascade Q values for sharp ultrasonic rejection.
const BUTTERWORTH_4_Q1: f32 = 0.541_196_1;
const BUTTERWORTH_4_Q2: f32 = 1.306_563;
const RAMP_SECS: f64 = 0.005;
const AMBIENCE_RAMP_SECS: f64 = 0.015;
const DENORMAL_THRESHOLD_F32: f32 = 1.0e-24;
const DENORMAL_THRESHOLD_F64: f64 = 1.0e-24;
/// Unified noise-floor gate thresholds (-55 dBFS .. -43 dBFS) preventing hiss pumping.
const NOISE_GATE_LO: f32 = 0.001_778_3;
const NOISE_GATE_HI: f32 = 0.007_079_5;
/// Headroom ceiling for upward auto-makeup inside DynamicBoost / VolumeLeveler (-0.54 dBFS)
/// so upward gain never creates new digital overs while leaving downward headroom uncrushed.
const UPWARD_MAKEUP_CEILING: f32 = 0.94;

#[inline]
fn flush_f32(v: &mut f32) {
    if !v.is_finite() || v.abs() < DENORMAL_THRESHOLD_F32 {
        *v = 0.0;
    }
}

#[inline]
fn flush_f64(v: &mut f64) {
    if !v.is_finite() || v.abs() < DENORMAL_THRESHOLD_F64 {
        *v = 0.0;
    }
}

#[inline]
fn clamp_param(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(EFFECT_MIN, EFFECT_MAX)
    } else {
        0.0
    }
}

#[inline]
fn noise_gate(level: f32) -> f32 {
    if level <= NOISE_GATE_LO {
        0.0
    } else {
        ((level - NOISE_GATE_LO) / (NOISE_GATE_HI - NOISE_GATE_LO)).clamp(0.0, 1.0)
    }
}

/// Shared 1-pole stereo RC highpass used for dynamics sidechains and reverb input.
#[derive(Clone, Copy, Debug)]
struct StereoOnePoleHpf {
    coeff: f32,
    prev_in: [f32; 2],
    prev_out: [f32; 2],
}

impl StereoOnePoleHpf {
    fn new() -> Self {
        Self {
            coeff: 0.98,
            prev_in: [0.0; 2],
            prev_out: [0.0; 2],
        }
    }

    fn configure(&mut self, sample_rate: f64, cutoff_hz: f64) {
        let dt = 1.0 / sample_rate;
        let rc = 1.0 / (TWO_PI_F64 * cutoff_hz);
        self.coeff = (rc / (rc + dt)) as f32;
    }

    fn reset(&mut self) {
        self.prev_in = [0.0; 2];
        self.prev_out = [0.0; 2];
    }

    #[inline]
    fn process(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let a = self.coeff;
        let out_l = a * (self.prev_out[0] + in_l - self.prev_in[0]);
        self.prev_in[0] = in_l;
        self.prev_out[0] = out_l;
        let out_r = a * (self.prev_out[1] + in_r - self.prev_in[1]);
        self.prev_in[1] = in_r;
        self.prev_out[1] = out_r;
        (out_l, out_r)
    }

    #[inline]
    fn flush(&mut self) {
        flush_f32(&mut self.prev_in[0]);
        flush_f32(&mut self.prev_in[1]);
        flush_f32(&mut self.prev_out[0]);
        flush_f32(&mut self.prev_out[1]);
    }
}

/// Peak-normalized 2nd + 3rd order polynomial harmonic synthesis.
///
/// Uses an instant-attack peak-hold envelope with a `1.05x` headroom divisor so
/// `|u| <= 0.952 < 1.0` on every cycle and transient — eliminating per-cycle
/// hard-clipping and `H5+` aliasing while keeping harmonics strictly `<= 3 * f_max`.
#[inline]
fn poly_harmonics(x: f32, env: &mut f32, rel_beta: f32, w2: f32, w3: f32) -> f32 {
    let e = x.abs().max(*env * rel_beta);
    *env = e;
    let gate = noise_gate(e);
    if gate <= 0.0 {
        return 0.0;
    }
    let u = (x / (1.05 * e)).clamp(-1.0, 1.0);
    let u2 = u * u;
    let u3 = u2 * u;
    gate * e * (w2 * u2 + w3 * u3)
}

/// Clarity: 2nd-order High-Shelf (+0..+5.5 dB @ 3.5 kHz) paired with a
/// peak-normalized polynomial air/presence harmonic exciter
/// (pre-BPF `2.2–4.5 kHz` 4th-order LPF -> `H2 + H3` -> disjoint post-BPF `5.8–15.5 kHz`).
///
/// The 4th-order pre-LPF (scaled to `<= 0.13 * sr`) and `< 32 kHz` exciter bypass
/// guarantee `3 * f_max < fs / 2` with >28 dB ultrasonic rejection even at 44.1 kHz
/// and zero aliasing on 8–24 kHz VoIP/HFP streams.
pub struct ClarityEffect {
    pub enabled: bool,
    pub value: f32,
    sample_rate: f32,
    exciter_allowed: bool,
    exciter_mix: f32,
    exciter_mix_current: f32,
    smooth_alpha: f32,
    env_rel_beta: f32,
    env: [f32; 2],
    shelf: BiquadSection,
    sc_hpf: BiquadSection,
    sc_lpf: [BiquadSection; 2],
    post_hpf: BiquadSection,
    post_lpf: BiquadSection,
}

impl ClarityEffect {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let mut eff = Self {
            enabled: true,
            value: 0.0,
            sample_rate: sr,
            exciter_allowed: sr >= 32_000.0,
            exciter_mix: 0.0,
            exciter_mix_current: 0.0,
            smooth_alpha: 0.005,
            env_rel_beta: 0.999,
            env: [0.0; 2],
            shelf: BiquadSection::default(),
            sc_hpf: BiquadSection::default(),
            sc_lpf: [BiquadSection::default(); 2],
            post_hpf: BiquadSection::default(),
            post_lpf: BiquadSection::default(),
        };
        eff.set_sample_rate(sr);
        eff
    }

    #[inline]
    fn is_target_active(&self) -> bool {
        self.enabled && self.value > 0.0
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        self.sample_rate = sample_rate;
        self.exciter_allowed = sample_rate >= 32_000.0;
        let sr = sample_rate as f64;
        self.smooth_alpha = smooth_alpha_secs(sr, RAMP_SECS);
        self.env_rel_beta = (-1.0 / (0.045 * sr)).exp() as f32;
        let lpf_fc = 4500.0_f32.min(0.13 * sample_rate);
        self.sc_hpf
            .set_coeffs_immediate(design_highpass(sample_rate, 2200.0, BUTTERWORTH_Q));
        self.sc_lpf[0].set_coeffs_immediate(design_lowpass(sample_rate, lpf_fc, BUTTERWORTH_4_Q1));
        self.sc_lpf[1].set_coeffs_immediate(design_lowpass(sample_rate, lpf_fc, BUTTERWORTH_4_Q2));
        self.post_hpf
            .set_coeffs_immediate(design_highpass(sample_rate, 5800.0, BUTTERWORTH_Q));
        self.post_lpf
            .set_coeffs_immediate(design_lowpass(sample_rate, 15_500.0, BUTTERWORTH_Q));
        self.recalc(true);
    }

    pub fn set_value(&mut self, value: f32, enabled: bool) {
        self.value = clamp_param(value);
        self.enabled = enabled;
        self.recalc(false);
    }

    pub fn snap_to_target(&mut self) {
        self.recalc(true);
    }

    pub fn reset_state(&mut self) {
        self.shelf.reset_state();
        self.sc_hpf.reset_state();
        self.sc_lpf[0].reset_state();
        self.sc_lpf[1].reset_state();
        self.post_hpf.reset_state();
        self.post_lpf.reset_state();
        self.env = [0.0; 2];
        self.exciter_mix_current = self.exciter_mix;
    }

    fn recalc(&mut self, immediate: bool) {
        let active = self.is_target_active();
        let t = if active { self.value * 0.1 } else { 0.0 };
        let target = if active {
            design_high_shelf(self.sample_rate, 3500.0, t * 5.5, BUTTERWORTH_Q)
        } else {
            ParametricCoeffs::default()
        };
        let target_mix = if self.exciter_allowed { t * 0.18 } else { 0.0 };
        if immediate {
            self.shelf.set_coeffs_immediate(target);
            self.exciter_mix = target_mix;
            self.exciter_mix_current = target_mix;
        } else {
            let ramp = (self.sample_rate * RAMP_SECS as f32).round().max(1.0) as u32;
            self.shelf.ramp_to(target, ramp);
            self.exciter_mix = target_mix;
        }
    }

    #[inline]
    pub fn process_buffer(&mut self, samples: &mut [f32]) {
        if !self.is_target_active() && !self.shelf.is_active() && self.exciter_mix_current < 1e-5 {
            return;
        }
        let target_mix = self.exciter_mix;
        let smooth = self.smooth_alpha;
        let env_rel = self.env_rel_beta;

        for frame in samples.as_chunks_mut::<2>().0 {
            let in_l = frame[0];
            let in_r = frame[1];

            let (shelf_l, shelf_r) = self.shelf.process_stereo(in_l, in_r);

            self.exciter_mix_current += (target_mix - self.exciter_mix_current) * smooth;
            let mix = self.exciter_mix_current;

            if mix > 1e-5 {
                let (hp_l, hp_r) = self.sc_hpf.process_stereo(in_l, in_r);
                let (lp1_l, lp1_r) = self.sc_lpf[0].process_stereo(hp_l, hp_r);
                let (bp_l, bp_r) = self.sc_lpf[1].process_stereo(lp1_l, lp1_r);

                let harm_l = poly_harmonics(bp_l, &mut self.env[0], env_rel, 0.60, 0.40);
                let harm_r = poly_harmonics(bp_r, &mut self.env[1], env_rel, 0.60, 0.40);

                let (ph_l, ph_r) = self.post_hpf.process_stereo(harm_l, harm_r);
                let (clean_l, clean_r) = self.post_lpf.process_stereo(ph_l, ph_r);

                frame[0] = shelf_l + mix * clean_l;
                frame[1] = shelf_r + mix * clean_r;
            } else {
                frame[0] = shelf_l;
                frame[1] = shelf_r;
            }
        }

        if !self.is_target_active() && !self.shelf.is_active() && self.exciter_mix_current < 1e-5 {
            self.exciter_mix_current = 0.0;
            self.reset_state();
            return;
        }

        self.shelf.flush_denormals();
        self.sc_hpf.flush_denormals();
        self.sc_lpf[0].flush_denormals();
        self.sc_lpf[1].flush_denormals();
        self.post_hpf.flush_denormals();
        self.post_lpf.flush_denormals();
        flush_f32(&mut self.env[0]);
        flush_f32(&mut self.env[1]);
    }
}

/// Surround Sound: Mid/Side stereo widener applying a 2nd-order High-Shelf
/// (`+0..+5.3 dB` @ `200 Hz`) exclusively to the Side channel (`S`).
///
/// Sub-bass below ~150 Hz stays mono-tight, while Mid (`M = 0.5*(L+R)`) passes
/// completely untouched at unity (`1.0`) for 100% mono compatibility and zero
/// center-dialogue attenuation.
pub struct SurroundEffect {
    pub enabled: bool,
    pub value: f32,
    sample_rate: f32,
    side_shelf: BiquadSection,
}

impl SurroundEffect {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let mut eff = Self {
            enabled: true,
            value: 0.0,
            sample_rate: sr,
            side_shelf: BiquadSection::default(),
        };
        eff.set_sample_rate(sr);
        eff
    }

    #[inline]
    fn is_target_active(&self) -> bool {
        self.enabled && self.value > 0.0
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        self.sample_rate = sample_rate;
        self.recalc(true);
    }

    pub fn set_value(&mut self, value: f32, enabled: bool) {
        self.value = clamp_param(value);
        self.enabled = enabled;
        self.recalc(false);
    }

    pub fn snap_to_target(&mut self) {
        self.recalc(true);
    }

    pub fn reset_state(&mut self) {
        self.side_shelf.reset_state();
    }

    fn recalc(&mut self, immediate: bool) {
        let active = self.is_target_active();
        let target = if active {
            let t = self.value * 0.1;
            // Up to +5.3 dB (~1.85x) Side shelf above 200 Hz; sub-bass Side stays ~0 dB.
            design_high_shelf(self.sample_rate, 200.0, t * 5.3, BUTTERWORTH_Q)
        } else {
            ParametricCoeffs::default()
        };
        if immediate {
            self.side_shelf.set_coeffs_immediate(target);
        } else {
            let ramp = (self.sample_rate * RAMP_SECS as f32).round().max(1.0) as u32;
            self.side_shelf.ramp_to(target, ramp);
        }
    }

    #[inline]
    pub fn process_buffer(&mut self, samples: &mut [f32]) {
        if !self.is_target_active() && !self.side_shelf.is_active() {
            return;
        }

        for frame in samples.as_chunks_mut::<2>().0 {
            let l = frame[0];
            let r = frame[1];
            let mid = 0.5 * (l + r);
            let side = 0.5 * (l - r);

            let side_out = self.side_shelf.process_mono(side);

            frame[0] = mid + side_out;
            frame[1] = mid - side_out;
        }

        self.side_shelf.flush_denormals();
    }
}

/// Bass Boost: 2nd-order Low-Shelf (+0..+8 dB @ 85 Hz, Q=0.75) plus a parallel
/// psychoacoustic upper-harmonic exciter (pre-LPF `95 Hz` -> peak-normalized
/// `H2 + H3` -> disjoint post-BPF `120–280 Hz`).
///
/// The disjoint `120 Hz` post-HPF strips DC and fundamental `< 95 Hz` so there
/// is zero phase cancellation against the `85 Hz` low-shelf while generating
/// warm missing-fundamental upper-bass perception on small speakers/headphones.
pub struct BassBoostEffect {
    pub enabled: bool,
    pub value: f32,
    sample_rate: f32,
    sat_mix: f32,
    sat_mix_current: f32,
    smooth_alpha: f32,
    env_rel_beta: f32,
    env: [f32; 2],
    shelf: BiquadSection,
    sub_lpf: BiquadSection,
    bp_hpf: BiquadSection,
    bp_lpf: BiquadSection,
}

impl BassBoostEffect {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let mut eff = Self {
            enabled: true,
            value: 0.0,
            sample_rate: sr,
            sat_mix: 0.0,
            sat_mix_current: 0.0,
            smooth_alpha: 0.005,
            env_rel_beta: 0.999,
            env: [0.0; 2],
            shelf: BiquadSection::default(),
            sub_lpf: BiquadSection::default(),
            bp_hpf: BiquadSection::default(),
            bp_lpf: BiquadSection::default(),
        };
        eff.set_sample_rate(sr);
        eff
    }

    #[inline]
    fn is_target_active(&self) -> bool {
        self.enabled && self.value > 0.0
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        self.sample_rate = sample_rate;
        let sr = sample_rate as f64;
        self.smooth_alpha = smooth_alpha_secs(sr, RAMP_SECS);
        // 150 ms peak-hold release keeps sub-bass envelope smooth across low-frequency cycles.
        self.env_rel_beta = (-1.0 / (0.150 * sr)).exp() as f32;
        self.sub_lpf
            .set_coeffs_immediate(design_lowpass(sample_rate, 95.0, BUTTERWORTH_Q));
        self.bp_hpf
            .set_coeffs_immediate(design_highpass(sample_rate, 120.0, BUTTERWORTH_Q));
        self.bp_lpf
            .set_coeffs_immediate(design_lowpass(sample_rate, 280.0, BUTTERWORTH_Q));
        self.recalc(true);
    }

    pub fn set_value(&mut self, value: f32, enabled: bool) {
        self.value = clamp_param(value);
        self.enabled = enabled;
        self.recalc(false);
    }

    pub fn snap_to_target(&mut self) {
        self.recalc(true);
    }

    pub fn reset_state(&mut self) {
        self.shelf.reset_state();
        self.sub_lpf.reset_state();
        self.bp_hpf.reset_state();
        self.bp_lpf.reset_state();
        self.env = [0.0; 2];
        self.sat_mix_current = self.sat_mix;
    }

    fn recalc(&mut self, immediate: bool) {
        let active = self.is_target_active();
        let t = if active { self.value * 0.1 } else { 0.0 };
        let target = if active {
            design_low_shelf(self.sample_rate, 85.0, t * 8.0, 0.75)
        } else {
            ParametricCoeffs::default()
        };
        if immediate {
            self.shelf.set_coeffs_immediate(target);
            self.sat_mix = t * 0.22;
            self.sat_mix_current = self.sat_mix;
        } else {
            let ramp = (self.sample_rate * RAMP_SECS as f32).round().max(1.0) as u32;
            self.shelf.ramp_to(target, ramp);
            self.sat_mix = t * 0.22;
        }
    }

    #[inline]
    pub fn process_buffer(&mut self, samples: &mut [f32]) {
        if !self.is_target_active() && !self.shelf.is_active() && self.sat_mix_current < 1e-5 {
            return;
        }
        let target_mix = self.sat_mix;
        let smooth = self.smooth_alpha;
        let env_rel = self.env_rel_beta;

        for frame in samples.as_chunks_mut::<2>().0 {
            let in_l = frame[0];
            let in_r = frame[1];

            let (shelf_l, shelf_r) = self.shelf.process_stereo(in_l, in_r);

            self.sat_mix_current += (target_mix - self.sat_mix_current) * smooth;
            let mix = self.sat_mix_current;

            if mix > 1e-5 {
                let (sub_l, sub_r) = self.sub_lpf.process_stereo(in_l, in_r);
                let sat_l = poly_harmonics(sub_l, &mut self.env[0], env_rel, 0.65, 0.35);
                let sat_r = poly_harmonics(sub_r, &mut self.env[1], env_rel, 0.65, 0.35);
                let (hp_l, hp_r) = self.bp_hpf.process_stereo(sat_l, sat_r);
                let (bp_l, bp_r) = self.bp_lpf.process_stereo(hp_l, hp_r);

                frame[0] = shelf_l + mix * bp_l;
                frame[1] = shelf_r + mix * bp_r;
            } else {
                frame[0] = shelf_l;
                frame[1] = shelf_r;
            }
        }

        if !self.is_target_active() && !self.shelf.is_active() && self.sat_mix_current < 1e-5 {
            self.sat_mix_current = 0.0;
            self.reset_state();
            return;
        }

        self.shelf.flush_denormals();
        self.sub_lpf.flush_denormals();
        self.bp_hpf.flush_denormals();
        self.bp_lpf.flush_denormals();
        flush_f32(&mut self.env[0]);
        flush_f32(&mut self.env[1]);
    }
}

/// Dynamic Boost: zero-latency stereo-linked RMS compressor + noise-gated
/// auto-makeup (`150 Hz` HPF sidechain).
///
/// Upward makeup is instantaneously bounded so it never pushes peaks above
/// `-0.54 dBFS`, while downward compression leaves pre-master peak headroom
/// completely uncrushed for post-FX `Master Gain` and the unified stereo-linked
/// safety limiter.
pub struct DynamicBoostEffect {
    pub enabled: bool,
    pub value: f32,
    max_makeup: f32,
    down_slope: f32,
    target_rms: f32,
    active_mix: f32,
    smooth_alpha: f32,
    sc_hpf: StereoOnePoleHpf,
    rms_sq: f64,
    rms_alpha: f64,
    rms_gain: f32,
    gain_attack_alpha: f32,
    gain_release_alpha: f32,
}

impl DynamicBoostEffect {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let mut eff = Self {
            enabled: true,
            value: 0.0,
            max_makeup: 1.0,
            down_slope: 0.0,
            target_rms: 0.14,
            active_mix: 0.0,
            smooth_alpha: 0.005,
            sc_hpf: StereoOnePoleHpf::new(),
            rms_sq: 0.0,
            rms_alpha: 0.0001,
            rms_gain: 1.0,
            gain_attack_alpha: 0.001,
            gain_release_alpha: 0.00003,
        };
        eff.set_sample_rate(sr);
        eff
    }

    #[inline]
    fn is_target_active(&self) -> bool {
        self.enabled && self.value > 0.0
    }

    /// Current upward gain applied by DynamicBoost (`>= 1.0`) so downstream
    /// `VolumeLeveler` caps combined upward makeup cleanly.
    #[inline]
    pub fn current_upward_gain(&self) -> f32 {
        if self.active_mix > 1e-4 && self.rms_gain > 1.0 {
            1.0 + (self.rms_gain - 1.0) * self.active_mix
        } else {
            1.0
        }
    }

    pub fn snap_to_target(&mut self) {
        self.active_mix = if self.is_target_active() { 1.0 } else { 0.0 };
        if !self.is_target_active() {
            self.reset_state();
        }
    }

    pub fn reset_state(&mut self) {
        self.sc_hpf.reset();
        self.rms_sq = 0.0;
        self.rms_gain = 1.0;
        self.active_mix = if self.is_target_active() { 1.0 } else { 0.0 };
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        let sr = sample_rate as f64;
        self.smooth_alpha = smooth_alpha_secs(sr, RAMP_SECS);
        self.sc_hpf.configure(sr, 150.0);
        self.rms_alpha = 1.0 - (-1.0 / (0.300 * sr)).exp();
        self.gain_attack_alpha = smooth_alpha_secs(sr, 0.045);
        self.gain_release_alpha = smooth_alpha_secs(sr, 0.650);
    }

    pub fn set_value(&mut self, value: f32, enabled: bool) {
        self.value = clamp_param(value);
        self.enabled = enabled;
        let t = if self.is_target_active() {
            self.value * 0.1
        } else {
            0.0
        };
        // Up to +10 dB upward auto-makeup and ~2.2:1 downward RMS compression at 10.0.
        self.max_makeup = 10.0_f32.powf((t * 10.0) / 20.0);
        self.down_slope = 0.55 * t;
        // -17.1 dBFS to -13.2 dBFS target RMS keeps mastered audio musical and controlled.
        self.target_rms = 0.14 + 0.08 * t;
    }

    #[inline]
    pub fn process_buffer(&mut self, samples: &mut [f32]) {
        let target_active = self.is_target_active();
        if !target_active && self.active_mix < 1e-4 {
            return;
        }
        let target_mix = if target_active { 1.0 } else { 0.0 };
        let smooth = self.smooth_alpha;
        let max_makeup = self.max_makeup;
        let down_slope = self.down_slope;
        let target_rms = self.target_rms;
        let rms_alpha = self.rms_alpha;
        let g_att = self.gain_attack_alpha;
        let g_rel = self.gain_release_alpha;

        for frame in samples.as_chunks_mut::<2>().0 {
            let in_l = frame[0];
            let in_r = frame[1];

            self.active_mix += (target_mix - self.active_mix) * smooth;

            // 150 Hz HPF sidechain prevents sub-bass kicks from pumping vocals/dialogue.
            let (sc_l, sc_r) = self.sc_hpf.process(in_l, in_r);

            let l64 = sc_l as f64;
            let r64 = sc_r as f64;
            let stereo_sq = 0.5 * (l64 * l64 + r64 * r64);
            self.rms_sq += (stereo_sq - self.rms_sq) * rms_alpha;
            let rms = self.rms_sq.max(0.0).sqrt() as f32;

            let desired_gain = if !target_active {
                1.0
            } else {
                let gate = noise_gate(rms);
                if gate <= 0.0 {
                    1.0
                } else if rms < target_rms {
                    let up = (target_rms / rms).powf(0.65).clamp(1.0, max_makeup);
                    1.0 + gate * (up - 1.0)
                } else {
                    // Smooth downward RMS compression above target_rms.
                    (target_rms / rms).powf(down_slope).clamp(0.25, 1.0)
                }
            };

            let alpha = if desired_gain < self.rms_gain {
                g_att
            } else {
                g_rel
            };
            self.rms_gain += (desired_gain - self.rms_gain) * alpha;

            // Instantaneously duck upward makeup (never below 1.0) on sudden transients so
            // upward auto-makeup never creates new clipping while leaving downward headroom intact.
            let raw_peak = in_l.abs().max(in_r.abs());
            if self.rms_gain > 1.0 && raw_peak * self.rms_gain > UPWARD_MAKEUP_CEILING {
                self.rms_gain = (UPWARD_MAKEUP_CEILING / raw_peak).clamp(1.0, self.rms_gain);
            }

            let eff_gain = 1.0 + (self.rms_gain - 1.0) * self.active_mix;
            frame[0] = in_l * eff_gain;
            frame[1] = in_r * eff_gain;
        }

        if !target_active && self.active_mix < 1e-4 {
            self.active_mix = 0.0;
            self.reset_state();
            return;
        }

        self.sc_hpf.flush();
        flush_f64(&mut self.rms_sq);
        if !self.rms_gain.is_finite() {
            self.rms_gain = 1.0;
        }
    }
}

/// Per-sample bidirectional loudness leveler (`0.0..=4.0`, cleanly off below `0.05`).
///
/// Scales strength continuously from unity at `0.05` up to full leveling at `4.0`
/// (zero threshold step jump), uses a 120 Hz HPF stereo sidechain and `-55 dBFS`
/// noise gate, and coordinates combined upward makeup with `DynamicBoostEffect`.
pub struct VolumeLeveler {
    pub value: f32,
    target_rms: f32,
    strength: f32,
    max_boost: f32,
    min_cut: f32,
    sc_hpf: StereoOnePoleHpf,
    rms_sq: f64,
    rms_alpha: f64,
    gain: f32,
    attack_alpha: f32,
    release_alpha: f32,
    off_alpha: f32,
}

impl VolumeLeveler {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let mut lvl = Self {
            value: 0.0,
            target_rms: 0.0,
            strength: 0.0,
            max_boost: 1.0,
            min_cut: 1.0,
            sc_hpf: StereoOnePoleHpf::new(),
            rms_sq: 0.0,
            rms_alpha: 0.0001,
            gain: 1.0,
            attack_alpha: 0.001,
            release_alpha: 0.0001,
            off_alpha: 0.002,
        };
        lvl.set_sample_rate(sr);
        lvl
    }

    #[inline]
    fn is_target_active(&self) -> bool {
        self.value >= VOLUME_LEVELING_OFF_THRESHOLD
    }

    pub fn snap_to_target(&mut self) {
        if !self.is_target_active() {
            self.reset_state();
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        let sr = sample_rate as f64;
        self.sc_hpf.configure(sr, 120.0);
        self.rms_alpha = 1.0 - (-1.0 / (0.400 * sr)).exp();
        self.attack_alpha = smooth_alpha_secs(sr, 0.080);
        self.release_alpha = smooth_alpha_secs(sr, 0.450);
        self.off_alpha = smooth_alpha_secs(sr, 0.015);
    }

    pub fn set_value(&mut self, value: f32) {
        let clamped = if value.is_finite() {
            value.clamp(VOLUME_LEVELING_MIN, VOLUME_LEVELING_MAX)
        } else {
            0.0
        };
        self.value = clamped;
        if clamped < VOLUME_LEVELING_OFF_THRESHOLD {
            self.target_rms = 0.0;
            self.strength = 0.0;
            self.max_boost = 1.0;
            self.min_cut = 1.0;
        } else {
            let s = ((clamped - VOLUME_LEVELING_OFF_THRESHOLD)
                / (VOLUME_LEVELING_MAX - VOLUME_LEVELING_OFF_THRESHOLD))
                .clamp(0.0, 1.0);
            // -16.5 dBFS (0.1496) up to -13.0 dBFS (0.2239), aligned with DynamicBoost.
            self.target_rms = 0.149_6 * 10.0_f32.powf((3.5 * s) / 20.0);
            // Continuous onset from 0 at 0.05 to full bidirectional leveling at 4.0.
            let strength = s.sqrt();
            self.strength = strength;
            self.max_boost = 10.0_f32.powf((12.0 * strength) / 20.0);
            self.min_cut = 10.0_f32.powf((-12.0 * strength) / 20.0);
        }
    }

    pub fn reset_state(&mut self) {
        self.sc_hpf.reset();
        self.rms_sq = 0.0;
        self.gain = 1.0;
    }

    #[inline]
    pub fn process_buffer(&mut self, samples: &mut [f32], prior_upward_gain: f32) {
        let active = self.is_target_active();
        if !active && (self.gain - 1.0).abs() < 1e-4 {
            return;
        }

        let rms_alpha = self.rms_alpha;
        let target_rms = self.target_rms;
        let strength = self.strength;
        let effective_max_boost = (self.max_boost / prior_upward_gain.max(1.0)).max(1.0);
        let min_cut = self.min_cut;
        let att = self.attack_alpha;
        let rel = self.release_alpha;
        let off_a = self.off_alpha;

        for frame in samples.as_chunks_mut::<2>().0 {
            let in_l = frame[0];
            let in_r = frame[1];

            if !active {
                self.gain += (1.0 - self.gain) * off_a;
            } else {
                let (sc_l, sc_r) = self.sc_hpf.process(in_l, in_r);
                let l64 = sc_l as f64;
                let r64 = sc_r as f64;
                let stereo_sq = 0.5 * (l64 * l64 + r64 * r64);
                self.rms_sq += (stereo_sq - self.rms_sq) * rms_alpha;
                let rms = self.rms_sq.max(0.0).sqrt() as f32;

                let gate = noise_gate(rms);
                let desired = if gate <= 0.0 {
                    1.0
                } else {
                    let raw = (target_rms / rms)
                        .powf(strength)
                        .clamp(min_cut, effective_max_boost);
                    1.0 + gate * (raw - 1.0)
                };

                let alpha = if desired < self.gain { att } else { rel };
                self.gain += (desired - self.gain) * alpha;
            }

            let raw_peak = in_l.abs().max(in_r.abs());
            if self.gain > 1.0 && raw_peak * self.gain > UPWARD_MAKEUP_CEILING {
                self.gain = (UPWARD_MAKEUP_CEILING / raw_peak).clamp(1.0, self.gain);
            }

            frame[0] = in_l * self.gain;
            frame[1] = in_r * self.gain;
        }

        if !active && (self.gain - 1.0).abs() < 1e-4 {
            self.reset_state();
            return;
        }

        self.sc_hpf.flush();
        flush_f64(&mut self.rms_sq);
        if !self.gain.is_finite() {
            self.gain = 1.0;
        }
    }
}

const MAX_REVERB_SR: f64 = 192_000.0;
const NUM_COMBS: usize = 4;
const NUM_ALLPASS: usize = 2;

/// Mutually-prime-proportioned comb delay times (seconds) in 29.7–43.7 ms,
/// with alternating coprime stereo offsets on the right channel to avoid Haas image pull.
const COMB_TIMES_L: [f64; NUM_COMBS] = [0.02971, 0.03413, 0.03889, 0.04373];
const COMB_TIMES_R: [f64; NUM_COMBS] = [0.03011, 0.03371, 0.03931, 0.04327];
const ALLPASS_TIMES_L: [f64; NUM_ALLPASS] = [0.00512, 0.00173];
const ALLPASS_TIMES_R: [f64; NUM_ALLPASS] = [0.00547, 0.00197];

struct LowpassComb {
    buf: Box<[f32]>,
    len: usize,
    idx: usize,
    feedback: f32,
    damp_state: f32,
}

impl LowpassComb {
    fn new(max_secs: f64) -> Self {
        let cap = ((max_secs * MAX_REVERB_SR).ceil() as usize).max(16);
        Self {
            buf: vec![0.0_f32; cap].into_boxed_slice(),
            len: 16,
            idx: 0,
            feedback: 0.7,
            damp_state: 0.0,
        }
    }

    fn configure(&mut self, delay_secs: f64, sample_rate: f64, rt60_secs: f64) {
        let samples = ((delay_secs * sample_rate).round() as usize).clamp(1, self.buf.len());
        self.len = samples;
        self.idx = 0;
        self.buf.fill(0.0);
        self.damp_state = 0.0;
        self.update_feedback(delay_secs, rt60_secs);
    }

    fn update_feedback(&mut self, delay_secs: f64, rt60_secs: f64) {
        let fb = 10.0_f64.powf(-3.0 * delay_secs / rt60_secs.max(0.1));
        self.feedback = fb.clamp(0.0, 0.96) as f32;
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.damp_state = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32, damp: f32, one_minus_damp: f32) -> f32 {
        let out = self.buf[self.idx];
        let mut d = out * one_minus_damp + self.damp_state * damp;
        flush_f32(&mut d);
        self.damp_state = d;
        let mut next = input + d * self.feedback;
        flush_f32(&mut next);
        self.buf[self.idx] = next;
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        out
    }
}

struct AllpassFilter {
    buf: Box<[f32]>,
    len: usize,
    idx: usize,
}

impl AllpassFilter {
    fn new(max_secs: f64) -> Self {
        let cap = ((max_secs * MAX_REVERB_SR).ceil() as usize).max(8);
        Self {
            buf: vec![0.0_f32; cap].into_boxed_slice(),
            len: 8,
            idx: 0,
        }
    }

    fn configure(&mut self, delay_secs: f64, sample_rate: f64) {
        let samples = ((delay_secs * sample_rate).round() as usize).clamp(1, self.buf.len());
        self.len = samples;
        self.idx = 0;
        self.buf.fill(0.0);
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    /// True unity-magnitude Schroeder allpass: `H(z) = (-g + z^-M) / (1 - g z^-M)`.
    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        const G: f32 = 0.5;
        let delayed = self.buf[self.idx];
        let mut v = input + delayed * G;
        flush_f32(&mut v);
        self.buf[self.idx] = v;
        let out = delayed - v * G;
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        out
    }
}

/// Ambience: compact stereo reverb (4 parallel lowpass-comb + 2 series allpass per channel)
/// with pre-allocated buffers for up to 192 kHz (~240 KB total), unity dry path (`1.0`),
/// physically sample-rate-invariant RT60/damping, and 15 ms clickless wet fade-out.
pub struct AmbienceEffect {
    pub enabled: bool,
    pub value: f32,
    rt60_secs: f64,
    wet_gain: f32,
    wet_gain_current: f32,
    smooth_alpha: f32,
    in_hpf: StereoOnePoleHpf,
    in_lpf_coeff: f32,
    in_lpf_one_minus: f32,
    in_lpf_state: [f32; 2],
    damp_coeff: f32,
    damp_one_minus: f32,
    combs_l: [LowpassComb; NUM_COMBS],
    combs_r: [LowpassComb; NUM_COMBS],
    allpass_l: [AllpassFilter; NUM_ALLPASS],
    allpass_r: [AllpassFilter; NUM_ALLPASS],
}

impl AmbienceEffect {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let mut eff = Self {
            enabled: true,
            value: 0.0,
            rt60_secs: 0.6,
            wet_gain: 0.0,
            wet_gain_current: 0.0,
            smooth_alpha: 0.002,
            in_hpf: StereoOnePoleHpf::new(),
            in_lpf_coeff: 0.4,
            in_lpf_one_minus: 0.6,
            in_lpf_state: [0.0; 2],
            damp_coeff: 0.55,
            damp_one_minus: 0.45,
            combs_l: std::array::from_fn(|i| LowpassComb::new(COMB_TIMES_L[i])),
            combs_r: std::array::from_fn(|i| LowpassComb::new(COMB_TIMES_R[i])),
            allpass_l: std::array::from_fn(|i| AllpassFilter::new(ALLPASS_TIMES_L[i])),
            allpass_r: std::array::from_fn(|i| AllpassFilter::new(ALLPASS_TIMES_R[i])),
        };
        eff.set_sample_rate(sr);
        eff
    }

    #[inline]
    fn is_target_active(&self) -> bool {
        self.enabled && self.value > 0.0
    }

    pub fn snap_to_target(&mut self) {
        self.wet_gain_current = self.wet_gain;
        if !self.is_target_active() {
            self.reset_state();
        }
    }

    pub fn reset_state(&mut self) {
        self.in_hpf.reset();
        self.in_lpf_state = [0.0; 2];
        self.wet_gain_current = self.wet_gain;
        for c in self.combs_l.iter_mut().chain(self.combs_r.iter_mut()) {
            c.reset();
        }
        for a in self.allpass_l.iter_mut().chain(self.allpass_r.iter_mut()) {
            a.reset();
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        let sr = (sample_rate as f64).min(MAX_REVERB_SR);
        self.smooth_alpha = smooth_alpha_secs(sr, AMBIENCE_RAMP_SECS);

        // 180 Hz 1-pole HPF prevents DC/sub-bass buildup inside the reverb combs.
        self.in_hpf.configure(sr, 180.0);

        // Physically sample-rate-invariant 1-pole LPF coefficients: exp(-2*pi*fc/sr).
        let in_lp = (-TWO_PI_F64 * 7000.0 / sr).exp() as f32;
        self.in_lpf_coeff = in_lp;
        self.in_lpf_one_minus = 1.0 - in_lp;

        let damp = (-TWO_PI_F64 * 4500.0 / sr).exp() as f32;
        self.damp_coeff = damp;
        self.damp_one_minus = 1.0 - damp;

        self.in_hpf.reset();
        self.in_lpf_state = [0.0; 2];
        for i in 0..NUM_COMBS {
            self.combs_l[i].configure(COMB_TIMES_L[i], sr, self.rt60_secs);
            self.combs_r[i].configure(COMB_TIMES_R[i], sr, self.rt60_secs);
        }
        for i in 0..NUM_ALLPASS {
            self.allpass_l[i].configure(ALLPASS_TIMES_L[i], sr);
            self.allpass_r[i].configure(ALLPASS_TIMES_R[i], sr);
        }
    }

    pub fn set_value(&mut self, value: f32, enabled: bool) {
        self.value = clamp_param(value);
        self.enabled = enabled;
        if self.is_target_active() {
            let t = self.value * 0.1;
            self.rt60_secs = 0.45 + 1.35 * t as f64;
            // Concave wet curve makes low settings (1..3) gently audible without over-wetting 8..10.
            self.wet_gain = 0.26 * t.sqrt();
            for i in 0..NUM_COMBS {
                self.combs_l[i].update_feedback(COMB_TIMES_L[i], self.rt60_secs);
                self.combs_r[i].update_feedback(COMB_TIMES_R[i], self.rt60_secs);
            }
        } else {
            self.wet_gain = 0.0;
        }
    }

    #[inline]
    pub fn process_buffer(&mut self, samples: &mut [f32]) {
        let active = self.is_target_active();
        if !active && self.wet_gain_current < 1e-4 {
            return;
        }
        let in_c = self.in_lpf_coeff;
        let in_om = self.in_lpf_one_minus;
        let damp = self.damp_coeff;
        let damp_om = self.damp_one_minus;
        let target_wet = self.wet_gain;
        let smooth = self.smooth_alpha;

        for frame in samples.as_chunks_mut::<2>().0 {
            let dry_l = frame[0];
            let dry_r = frame[1];

            self.wet_gain_current += (target_wet - self.wet_gain_current) * smooth;

            // Gentle stereo cross-feed -> 180 Hz HPF -> 7 kHz LPF for clean spatial tail.
            let feed_l = 0.75 * dry_l + 0.25 * dry_r;
            let feed_r = 0.75 * dry_r + 0.25 * dry_l;

            let (hp_l, hp_r) = self.in_hpf.process(feed_l, feed_r);

            self.in_lpf_state[0] = hp_l * in_om + self.in_lpf_state[0] * in_c;
            self.in_lpf_state[1] = hp_r * in_om + self.in_lpf_state[1] * in_c;
            let in_l = self.in_lpf_state[0] * 0.25;
            let in_r = self.in_lpf_state[1] * 0.25;

            let mut acc_l = 0.0_f32;
            let mut acc_r = 0.0_f32;
            for i in 0..NUM_COMBS {
                acc_l += self.combs_l[i].process(in_l, damp, damp_om);
                acc_r += self.combs_r[i].process(in_r, damp, damp_om);
            }

            let mut wet_l = acc_l;
            let mut wet_r = acc_r;
            for i in 0..NUM_ALLPASS {
                wet_l = self.allpass_l[i].process(wet_l);
                wet_r = self.allpass_r[i].process(wet_r);
            }

            frame[0] = dry_l + self.wet_gain_current * wet_l;
            frame[1] = dry_r + self.wet_gain_current * wet_r;
        }

        if !active && self.wet_gain_current < 1e-4 {
            self.wet_gain_current = 0.0;
            self.reset_state();
            return;
        }

        self.in_hpf.flush();
        flush_f32(&mut self.in_lpf_state[0]);
        flush_f32(&mut self.in_lpf_state[1]);
    }
}
