//! Audio EQ Cookbook (Robert Bristow-Johnson) biquad filter design in `f64`
//! and real-time zero-allocation multi-band Graphic Equalizer.

use std::f64::consts::PI as PI_F64;

pub const MAX_EQ_BANDS: usize = 31;
pub const EQ_GAIN_MIN: f32 = -12.0;
pub const EQ_GAIN_MAX: f32 = 12.0;
pub const EQ_FREQ_MIN: f32 = 20.0;
pub const EQ_FREQ_MAX: f32 = 20_000.0;
pub const FILTER_Q_MIN: f32 = 1.0;
pub const FILTER_Q_MAX: f32 = 3.0;
pub const MASTER_GAIN_MIN: f32 = -20.0;
pub const MASTER_GAIN_MAX: f32 = 20.0;
pub const BALANCE_MIN: f32 = -20.0;
pub const BALANCE_MAX: f32 = 20.0;
pub const VOLUME_LEVELING_MIN: f32 = 0.0;
pub const VOLUME_LEVELING_MAX: f32 = 4.0;
pub const VOLUME_LEVELING_OFF_THRESHOLD: f32 = 0.05;
pub const EFFECT_MIN: f32 = 0.0;
pub const EFFECT_MAX: f32 = 10.0;

const MAX_BIQUAD_GAIN_DB: f32 = 20.0;
const MIN_DESIGN_FREQ: f32 = 10.0;
const RAMP_SECS: f32 = 0.005;
const DENORMAL_THRESHOLD: f64 = 1.0e-24;
const SETTLE_THRESHOLD: f64 = 1.0e-6;

/// Standard ISO 10-band 1-octave center frequencies (Hz).
pub const FREQS_10: [f32; 10] = [
    31.5, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub const FREQS_5: [f32; 5] = [62.5, 250.0, 1000.0, 4000.0, 16000.0];

pub const FREQS_15: [f32; 15] = [
    25.0, 40.0, 63.0, 100.0, 160.0, 250.0, 400.0, 630.0, 1000.0, 1600.0, 2500.0, 4000.0, 6300.0,
    10000.0, 16000.0,
];

pub const FREQS_20: [f32; 20] = [
    20.0, 31.5, 40.0, 63.0, 80.0, 125.0, 160.0, 250.0, 315.0, 500.0, 630.0, 1000.0, 1250.0, 2000.0,
    2500.0, 4000.0, 5000.0, 8000.0, 10000.0, 16000.0,
];

pub const FREQS_31: [f32; 31] = [
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0,
    8000.0, 10000.0, 12500.0, 16000.0, 20000.0,
];

#[derive(Clone, Copy, Debug)]
pub struct ParametricCoeffs {
    pub active: bool,
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for ParametricCoeffs {
    fn default() -> Self {
        Self {
            active: false,
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }
}

impl ParametricCoeffs {
    #[inline]
    fn normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        if !a0.is_finite() || a0.abs() < 1e-24 {
            return Self::default();
        }
        let inv = 1.0 / a0;
        let c = Self {
            active: true,
            b0: b0 * inv,
            b1: b1 * inv,
            b2: b2 * inv,
            a1: a1 * inv,
            a2: a2 * inv,
        };
        if c.b0.is_finite()
            && c.b1.is_finite()
            && c.b2.is_finite()
            && c.a1.is_finite()
            && c.a2.is_finite()
        {
            c
        } else {
            Self::default()
        }
    }
}

/// Canonical sample-rate guard shared across DSP stages and spectrum analyzer.
#[inline]
pub fn valid_sample_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    }
}

/// First-order exponential smoothing coefficient for time constant `secs`.
#[inline]
pub fn smooth_alpha_secs(sample_rate: f64, secs: f64) -> f32 {
    (1.0 - (-1.0 / (secs * sample_rate)).exp()) as f32
}

#[inline]
fn prepare_w0_alpha(sample_rate: f32, freq: f32, q: f32) -> Option<(f64, f64)> {
    if !sample_rate.is_finite()
        || !freq.is_finite()
        || !q.is_finite()
        || sample_rate <= 0.0
        || q <= 0.0
    {
        return None;
    }
    let sr = sample_rate as f64;
    let max_fc = 0.45 * sr;
    if max_fc <= MIN_DESIGN_FREQ as f64 {
        return None;
    }
    let fc = (freq as f64).clamp(MIN_DESIGN_FREQ as f64, max_fc);
    let w0 = 2.0 * PI_F64 * fc / sr;
    let cos_w0 = w0.cos();
    let sin_w0 = w0.sin();
    let alpha = sin_w0 / (2.0 * (q as f64).max(0.1));
    Some((cos_w0, alpha))
}

/// 2nd-order peaking EQ biquad (Audio EQ Cookbook).
pub fn design_peaking_eq(
    sample_rate: f32,
    center_freq: f32,
    boost_db: f32,
    q: f32,
) -> ParametricCoeffs {
    if !boost_db.is_finite()
        || boost_db.abs() < 1e-4
        || !center_freq.is_finite()
        || !sample_rate.is_finite()
        || center_freq >= 0.48 * sample_rate
    {
        return ParametricCoeffs::default();
    }
    let Some((cos_w0, alpha)) = prepare_w0_alpha(sample_rate, center_freq, q) else {
        return ParametricCoeffs::default();
    };
    let gain_db = boost_db.clamp(-MAX_BIQUAD_GAIN_DB, MAX_BIQUAD_GAIN_DB) as f64;
    let a = 10.0_f64.powf(gain_db / 40.0);

    let b0 = 1.0 + alpha * a;
    let b1 = -2.0 * cos_w0;
    let b2 = 1.0 - alpha * a;
    let a0 = 1.0 + alpha / a;
    let a1 = -2.0 * cos_w0;
    let a2 = 1.0 - alpha / a;

    ParametricCoeffs::normalized(b0, b1, b2, a0, a1, a2)
}

/// 2nd-order low-shelf biquad (Audio EQ Cookbook).
pub fn design_low_shelf(sample_rate: f32, freq: f32, gain_db: f32, q: f32) -> ParametricCoeffs {
    if !gain_db.is_finite() || gain_db.abs() < 1e-4 {
        return ParametricCoeffs::default();
    }
    let Some((cos_w0, alpha)) = prepare_w0_alpha(sample_rate, freq, q) else {
        return ParametricCoeffs::default();
    };
    let gain_db = gain_db.clamp(-MAX_BIQUAD_GAIN_DB, MAX_BIQUAD_GAIN_DB) as f64;
    let a = 10.0_f64.powf(gain_db / 40.0);
    let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

    let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
    let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
    let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
    let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
    let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
    let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

    ParametricCoeffs::normalized(b0, b1, b2, a0, a1, a2)
}

/// 2nd-order high-shelf biquad (Audio EQ Cookbook).
pub fn design_high_shelf(sample_rate: f32, freq: f32, gain_db: f32, q: f32) -> ParametricCoeffs {
    if !gain_db.is_finite() || gain_db.abs() < 1e-4 {
        return ParametricCoeffs::default();
    }
    let Some((cos_w0, alpha)) = prepare_w0_alpha(sample_rate, freq, q) else {
        return ParametricCoeffs::default();
    };
    let gain_db = gain_db.clamp(-MAX_BIQUAD_GAIN_DB, MAX_BIQUAD_GAIN_DB) as f64;
    let a = 10.0_f64.powf(gain_db / 40.0);
    let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

    let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
    let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
    let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
    let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
    let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
    let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

    ParametricCoeffs::normalized(b0, b1, b2, a0, a1, a2)
}

/// 2nd-order lowpass biquad (Audio EQ Cookbook).
pub fn design_lowpass(sample_rate: f32, freq: f32, q: f32) -> ParametricCoeffs {
    let Some((cos_w0, alpha)) = prepare_w0_alpha(sample_rate, freq, q) else {
        return ParametricCoeffs::default();
    };
    let one_minus_cos = 1.0 - cos_w0;
    let b0 = one_minus_cos * 0.5;
    let b1 = one_minus_cos;
    let b2 = one_minus_cos * 0.5;
    let a0 = 1.0 + alpha;
    let a1 = -2.0 * cos_w0;
    let a2 = 1.0 - alpha;

    ParametricCoeffs::normalized(b0, b1, b2, a0, a1, a2)
}

/// 2nd-order highpass biquad (Audio EQ Cookbook).
pub fn design_highpass(sample_rate: f32, freq: f32, q: f32) -> ParametricCoeffs {
    let Some((cos_w0, alpha)) = prepare_w0_alpha(sample_rate, freq, q) else {
        return ParametricCoeffs::default();
    };
    let one_plus_cos = 1.0 + cos_w0;
    let b0 = one_plus_cos * 0.5;
    let b1 = -one_plus_cos;
    let b2 = one_plus_cos * 0.5;
    let a0 = 1.0 + alpha;
    let a1 = -2.0 * cos_w0;
    let a2 = 1.0 - alpha;

    ParametricCoeffs::normalized(b0, b1, b2, a0, a1, a2)
}

/// Computes `base_q` matching `GraphicEq::recompute_q` so UI and DSP share the exact same Q.
pub fn compute_base_q(num_bands: usize, q_multiplier: f32) -> f32 {
    let freqs = default_frequencies_for_bands(num_bands);
    let min_f = freqs[0] as f64;
    let max_f = freqs[freqs.len() - 1] as f64;
    if num_bands <= 1 || min_f <= 0.0 {
        1.0
    } else {
        let ratio = max_f / min_f;
        let r = ratio.powf(1.0 / (num_bands - 1) as f64);
        let q = (r.sqrt() / (r - 1.0)) as f32 * q_multiplier.clamp(FILTER_Q_MIN, FILTER_Q_MAX);
        q.max(1.0)
    }
}

/// Evaluates the summed parametric EQ magnitude response (in dB) at `eval_freqs`.
pub fn evaluate_eq_response_db(
    sample_rate: f32,
    band_freqs: &[f32],
    band_gains: &[f32],
    filter_q: f32,
    eval_freqs: &[f32],
) -> Vec<f32> {
    let count = band_freqs.len().min(band_gains.len());
    let base_q = compute_base_q(count, filter_q);
    let coeffs: Vec<ParametricCoeffs> = (0..count)
        .filter_map(|i| {
            let g = band_gains[i];
            if g.abs() < 1e-4 {
                None
            } else {
                let c = design_peaking_eq(sample_rate, band_freqs[i], g, base_q);
                c.active.then_some(c)
            }
        })
        .collect();

    let mut out = vec![0.0_f32; eval_freqs.len()];
    if coeffs.is_empty() || sample_rate <= 0.0 {
        return out;
    }

    for (idx, &f) in eval_freqs.iter().enumerate() {
        let w = (2.0 * PI_F64 * (f as f64) / (sample_rate as f64)).clamp(0.0, PI_F64);
        let cw = w.cos();
        let sw = w.sin();
        let c2w = (2.0 * w).cos();
        let s2w = (2.0 * w).sin();

        let mut db_sum = 0.0_f64;
        for c in &coeffs {
            let num_re = c.b0 + c.b1 * cw + c.b2 * c2w;
            let num_im = -c.b1 * sw - c.b2 * s2w;
            let den_re = 1.0 + c.a1 * cw + c.a2 * c2w;
            let den_im = -c.a1 * sw - c.a2 * s2w;
            let num_sq = num_re * num_re + num_im * num_im;
            let den_sq = (den_re * den_re + den_im * den_im).max(1e-24);
            db_sum += 10.0 * (num_sq / den_sq).max(1e-12).log10();
        }
        out[idx] = db_sum as f32;
    }
    out
}

/// Stereo Transposed Direct Form II biquad section in `f64` with clickless
/// pole-matched coefficient interpolation and natural ring-down settling.
#[derive(Clone, Copy, Debug, Default)]
pub struct BiquadSection {
    pub coeffs: ParametricCoeffs,
    target_coeffs: ParametricCoeffs,
    step_b0: f64,
    step_b1: f64,
    step_b2: f64,
    step_a1: f64,
    step_a2: f64,
    ramp_remaining: u32,
    settling: bool,
    pub freq: f32,
    pub boost_db: f32,
    pub l_w1: f64,
    pub l_w2: f64,
    pub r_w1: f64,
    pub r_w2: f64,
}

impl BiquadSection {
    #[inline]
    pub fn is_active(&self) -> bool {
        self.coeffs.active || self.ramp_remaining > 0 || self.settling
    }

    pub fn set_coeffs_immediate(&mut self, coeffs: ParametricCoeffs) {
        self.coeffs = coeffs;
        self.target_coeffs = coeffs;
        self.ramp_remaining = 0;
        self.settling = false;
        if !coeffs.active {
            self.reset_state();
        }
    }

    /// Smoothly interpolates biquad coefficients over `ramp_samples` frames
    /// to prevent zipper noise and low-frequency pole-sweep chirps.
    pub fn ramp_to(&mut self, target: ParametricCoeffs, ramp_samples: u32) {
        if ramp_samples == 0 || (!self.is_active() && !target.active) {
            self.set_coeffs_immediate(target);
            return;
        }
        if !target.active {
            // Already settling to unity or ramping toward inactive with fixed poles.
            if self.settling || (self.ramp_remaining > 0 && !self.target_coeffs.active) {
                return;
            }
            // Pole-matched unity endpoint (b0=1, b1=a1, b2=a2): H(z) == 1 identically,
            // poles stay stationary (zero chirp), then natural ring-down settles state to 0.
            let unity = ParametricCoeffs {
                active: false,
                b0: 1.0,
                b1: self.coeffs.a1,
                b2: self.coeffs.a2,
                a1: self.coeffs.a1,
                a2: self.coeffs.a2,
            };
            let inv = 1.0 / ramp_samples as f64;
            self.settling = false;
            self.target_coeffs = unity;
            self.step_b0 = (unity.b0 - self.coeffs.b0) * inv;
            self.step_b1 = (unity.b1 - self.coeffs.b1) * inv;
            self.step_b2 = (unity.b2 - self.coeffs.b2) * inv;
            self.step_a1 = 0.0;
            self.step_a2 = 0.0;
            self.ramp_remaining = ramp_samples;
            return;
        }

        if !self.coeffs.active {
            // Start from pole-matched unity at target's poles: zero state + zero chirp.
            self.coeffs = ParametricCoeffs {
                active: true,
                b0: 1.0,
                b1: target.a1,
                b2: target.a2,
                a1: target.a1,
                a2: target.a2,
            };
        }
        self.settling = false;
        let inv = 1.0 / ramp_samples as f64;
        self.target_coeffs = target;
        self.step_b0 = (target.b0 - self.coeffs.b0) * inv;
        self.step_b1 = (target.b1 - self.coeffs.b1) * inv;
        self.step_b2 = (target.b2 - self.coeffs.b2) * inv;
        self.step_a1 = (target.a1 - self.coeffs.a1) * inv;
        self.step_a2 = (target.a2 - self.coeffs.a2) * inv;
        self.ramp_remaining = ramp_samples;
    }

    #[inline]
    fn advance_ramp(&mut self) {
        self.ramp_remaining -= 1;
        if self.ramp_remaining == 0 {
            if self.target_coeffs.active {
                self.coeffs = self.target_coeffs;
            } else {
                // Keep pole-matched unity running until internal state decays below -120 dBFS.
                self.coeffs = ParametricCoeffs {
                    active: true,
                    ..self.target_coeffs
                };
                self.settling = true;
            }
        } else {
            self.coeffs.b0 += self.step_b0;
            self.coeffs.b1 += self.step_b1;
            self.coeffs.b2 += self.step_b2;
            self.coeffs.a1 += self.step_a1;
            self.coeffs.a2 += self.step_a2;
        }
    }

    #[inline]
    pub fn process_stereo(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        if self.ramp_remaining > 0 {
            self.advance_ramp();
        }
        if !self.coeffs.active {
            return (in_l, in_r);
        }
        let c = self.coeffs;

        let xl = in_l as f64;
        let out_l = c.b0 * xl + self.l_w1;
        self.l_w1 = c.b1 * xl - c.a1 * out_l + self.l_w2;
        self.l_w2 = c.b2 * xl - c.a2 * out_l;

        let xr = in_r as f64;
        let out_r = c.b0 * xr + self.r_w1;
        self.r_w1 = c.b1 * xr - c.a1 * out_r + self.r_w2;
        self.r_w2 = c.b2 * xr - c.a2 * out_r;

        if self.settling {
            let max_state = self
                .l_w1
                .abs()
                .max(self.l_w2.abs())
                .max(self.r_w1.abs())
                .max(self.r_w2.abs());
            if !max_state.is_finite() || max_state < SETTLE_THRESHOLD {
                self.coeffs = ParametricCoeffs::default();
                self.settling = false;
                self.reset_state();
            }
        }

        (out_l as f32, out_r as f32)
    }

    #[inline]
    pub fn process_mono(&mut self, input: f32) -> f32 {
        if self.ramp_remaining > 0 {
            self.advance_ramp();
        }
        if !self.coeffs.active {
            return input;
        }
        let c = self.coeffs;
        let x = input as f64;
        let out = c.b0 * x + self.l_w1;
        self.l_w1 = c.b1 * x - c.a1 * out + self.l_w2;
        self.l_w2 = c.b2 * x - c.a2 * out;

        if self.settling {
            let max_state = self.l_w1.abs().max(self.l_w2.abs());
            if !max_state.is_finite() || max_state < SETTLE_THRESHOLD {
                self.coeffs = ParametricCoeffs::default();
                self.settling = false;
                self.reset_state();
            }
        }
        out as f32
    }

    #[inline]
    pub fn flush_denormals(&mut self) {
        for s in [
            &mut self.l_w1,
            &mut self.l_w2,
            &mut self.r_w1,
            &mut self.r_w2,
        ] {
            if !s.is_finite() || s.abs() < DENORMAL_THRESHOLD {
                *s = 0.0;
            }
        }
    }

    pub fn reset_state(&mut self) {
        self.l_w1 = 0.0;
        self.l_w2 = 0.0;
        self.r_w1 = 0.0;
        self.r_w2 = 0.0;
    }
}

pub fn default_frequencies_for_bands(num_bands: usize) -> &'static [f32] {
    match num_bands {
        5 => &FREQS_5,
        10 => &FREQS_10,
        15 => &FREQS_15,
        20 => &FREQS_20,
        31 => &FREQS_31,
        _ => &FREQS_10,
    }
}

/// Computes `(min_freq, max_freq)` adjustment bounds for band `band_idx` (0-based).
pub fn eq_band_freq_range(num_bands: usize, band_idx: usize) -> (f32, f32) {
    let freqs = default_frequencies_for_bands(num_bands);
    let min_all = freqs[0];
    let max_all = freqs[freqs.len() - 1];
    if num_bands <= 1 {
        return (min_all, max_all);
    }
    let ratio = (max_all as f64) / (min_all as f64);
    let i1 = band_idx + 1;

    let min_f = if i1 == 1 {
        min_all
    } else {
        let power = ((i1 - 1) * 2 - 1) as f64 / (num_bands * 2 - 2) as f64;
        let mut f = (min_all as f64 * ratio.powf(power)).round() as f32;
        if f < 1000.0 {
            f += 1.0;
        } else {
            f += 10.0;
        }
        f
    };

    let max_f = if i1 == num_bands {
        max_all
    } else {
        let power = (i1 * 2 - 1) as f64 / (num_bands * 2 - 2) as f64;
        (min_all as f64 * ratio.powf(power)).round() as f32
    };

    (min_f, max_f.max(min_f + 1.0))
}

pub const VALID_EQ_BAND_COUNTS: [usize; 5] = [5, 10, 15, 20, 31];

pub fn snap_band_count(n: usize) -> usize {
    *VALID_EQ_BAND_COUNTS
        .iter()
        .min_by_key(|&&c| c.abs_diff(n))
        .unwrap_or(&10)
}

/// Real-time zero-allocation multi-band Graphic Equalizer.
pub struct GraphicEq {
    pub eq_on: bool,
    pub num_bands: usize,
    pub q_multiplier: f32,
    pub base_q: f32,
    pub sample_rate: f32,
    pub sections: [BiquadSection; MAX_EQ_BANDS],
}

impl GraphicEq {
    pub fn new(sample_rate: f32) -> Self {
        let valid_sr = valid_sample_rate(sample_rate);
        let mut eq = Self {
            eq_on: true,
            num_bands: 10,
            q_multiplier: 1.0,
            base_q: 1.0,
            sample_rate: valid_sr,
            sections: [BiquadSection::default(); MAX_EQ_BANDS],
        };
        eq.set_num_bands(10);
        eq
    }

    #[inline]
    fn ramp_samples(&self) -> u32 {
        (self.sample_rate * RAMP_SECS).round().max(1.0) as u32
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        self.sample_rate = sample_rate;
        self.recalc_all(true);
    }

    pub fn set_num_bands(&mut self, num_bands: usize) {
        let num_bands = snap_band_count(num_bands);
        let freqs = default_frequencies_for_bands(num_bands);
        self.num_bands = num_bands;
        for (sec, &freq) in self.sections[..num_bands].iter_mut().zip(freqs.iter()) {
            sec.freq = freq;
            sec.boost_db = 0.0;
            sec.set_coeffs_immediate(ParametricCoeffs::default());
        }
        for sec in &mut self.sections[num_bands..MAX_EQ_BANDS] {
            *sec = BiquadSection::default();
        }
        self.recompute_q();
        self.recalc_all(true);
    }

    pub fn set_eq_on(&mut self, on: bool) {
        if self.eq_on == on {
            return;
        }
        self.eq_on = on;
        self.recalc_all(false);
    }

    fn recompute_q(&mut self) {
        self.base_q = compute_base_q(self.num_bands, self.q_multiplier);
    }

    pub fn reset_all_states(&mut self) {
        for sec in &mut self.sections {
            sec.reset_state();
        }
    }

    pub fn apply_preset(&mut self, p: &super::RtPresetPayload, immediate: bool) {
        self.eq_on = p.eq_on;
        let clamped_bands = snap_band_count(p.num_bands);
        let ramp = self.ramp_samples();
        self.num_bands = clamped_bands;
        for sec in &mut self.sections[clamped_bands..MAX_EQ_BANDS] {
            sec.boost_db = 0.0;
            if immediate {
                sec.set_coeffs_immediate(ParametricCoeffs::default());
            } else {
                sec.ramp_to(ParametricCoeffs::default(), ramp);
            }
        }
        self.q_multiplier = if p.filter_q.is_finite() {
            p.filter_q.clamp(FILTER_Q_MIN, FILTER_Q_MAX)
        } else {
            1.0
        };
        for i in 0..clamped_bands {
            self.sections[i].freq = if p.band_freqs[i].is_finite() {
                p.band_freqs[i].clamp(EQ_FREQ_MIN, EQ_FREQ_MAX)
            } else {
                1000.0
            };
            self.sections[i].boost_db = if p.band_gains[i].is_finite() {
                p.band_gains[i].clamp(EQ_GAIN_MIN, EQ_GAIN_MAX)
            } else {
                0.0
            };
        }
        self.recompute_q();
        self.recalc_all(immediate);
    }

    pub fn set_q_multiplier(&mut self, q_mult: f32) {
        self.q_multiplier = if q_mult.is_finite() {
            q_mult.clamp(FILTER_Q_MIN, FILTER_Q_MAX)
        } else {
            1.0
        };
        self.recompute_q();
        self.recalc_all(false);
    }

    pub fn set_band_boost(&mut self, band: usize, boost_db: f32) {
        if band >= self.num_bands {
            return;
        }
        let clamped = if boost_db.is_finite() {
            boost_db.clamp(EQ_GAIN_MIN, EQ_GAIN_MAX)
        } else {
            0.0
        };
        self.sections[band].boost_db = clamped;
        let target = if self.eq_on {
            design_peaking_eq(
                self.sample_rate,
                self.sections[band].freq,
                clamped,
                self.base_q,
            )
        } else {
            ParametricCoeffs::default()
        };
        let ramp = self.ramp_samples();
        self.sections[band].ramp_to(target, ramp);
    }

    pub fn set_band_freq(&mut self, band: usize, freq: f32) {
        if band >= self.num_bands {
            return;
        }
        let clamped = if freq.is_finite() {
            freq.clamp(EQ_FREQ_MIN, EQ_FREQ_MAX)
        } else {
            1000.0
        };
        self.sections[band].freq = clamped;
        let boost = self.sections[band].boost_db;
        let target = if self.eq_on {
            design_peaking_eq(self.sample_rate, clamped, boost, self.base_q)
        } else {
            ParametricCoeffs::default()
        };
        let ramp = self.ramp_samples();
        self.sections[band].ramp_to(target, ramp);
    }

    fn recalc_all(&mut self, immediate: bool) {
        let ramp = self.ramp_samples();
        for i in 0..self.num_bands {
            let c = if self.eq_on {
                design_peaking_eq(
                    self.sample_rate,
                    self.sections[i].freq,
                    self.sections[i].boost_db,
                    self.base_q,
                )
            } else {
                ParametricCoeffs::default()
            };
            if immediate {
                self.sections[i].set_coeffs_immediate(c);
            } else {
                self.sections[i].ramp_to(c, ramp);
            }
        }
    }

    #[inline]
    pub fn process_buffer(&mut self, samples: &mut [f32]) {
        if samples.len() < 2 {
            return;
        }

        // Section-outer, frame-inner loop keeps each biquad's coefficients/states
        // in registers across the buffer and naturally lets deactivated tail bands
        // finish their pole-matched unity ring-down clicklessly.
        for sec in &mut self.sections {
            if !sec.is_active() {
                continue;
            }
            for frame in samples.as_chunks_mut::<2>().0 {
                (frame[0], frame[1]) = sec.process_stereo(frame[0], frame[1]);
            }
            if sec.is_active() {
                sec.flush_denormals();
            }
        }
    }
}
