//! Real-time FFT spectrum analyzer (`rustfft`) consuming post-DSP mono samples
//! from a lock-free `rtrb` ring buffer on the UI/analyzer side.

use rustfft::{Fft, FftPlanner, num_complex::Complex};
use std::f32::consts::PI;
use std::sync::Arc;
use std::time::Instant;

use super::biquad::{BiquadSection, design_lowpass, valid_sample_rate};

pub const NUM_SPECTRUM_BANDS: usize = 10;
const FFT_SIZE: usize = 4096;
/// 4th-order Butterworth cascade Q values for ultrasonic anti-alias decimation.
const BUTTERWORTH_4_Q1: f32 = 0.541_196_1;
const BUTTERWORTH_4_Q2: f32 = 1.306_563;
/// Hann window equivalent noise bandwidth (ENBW) in FFT bins.
const HANN_ENBW: f32 = 1.5;
/// Time constants for frame-rate-independent bar smoothing (seconds).
const ATTACK_TAU_SECS: f32 = 0.035;
const RELEASE_TAU_SECS: f32 = 0.135;
/// Hold last FFT target across normal PipeWire quantum gaps (~21 ms) before decaying to zero.
const SILENCE_HOLD_SECS: f32 = 0.08;

/// Standard ISO 10-band 1-octave center frequencies (Hz).
pub const SPECTRUM_CENTERS: [f32; NUM_SPECTRUM_BANDS] = crate::dsp::biquad::FREQS_10;

/// Geometric 1-octave band edges (`fc / sqrt(2)` .. `fc * sqrt(2)`) in Hz.
const BAND_EDGES: [f32; NUM_SPECTRUM_BANDS + 1] = [
    22.27, 44.55, 88.74, 176.78, 353.55, 707.11, 1414.21, 2828.43, 5656.85, 11313.71, 22627.42,
];

fn decimation_for_rate(sr: f32) -> usize {
    if sr > 128_000.0 {
        4
    } else if sr > 64_000.0 {
        2
    } else {
        1
    }
}

pub struct SpectrumAnalyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    ring: Vec<f32>,
    ring_pos: usize,
    scratch: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    target_bands: [f32; NUM_SPECTRUM_BANDS],
    bands: [f32; NUM_SPECTRUM_BANDS],
    sample_rate: f32,
    decim: usize,
    decim_phase: usize,
    decim_lpf: [BiquadSection; 2],
    last_update: Option<Instant>,
    silent_secs: f32,
}

impl SpectrumAnalyzer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_sample_rate(sample_rate);
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let window: Vec<f32> = (0..FFT_SIZE)
            .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos()))
            .collect();
        let fft_scratch_len = fft.get_inplace_scratch_len();
        let mut analyzer = Self {
            fft,
            window,
            ring: vec![0.0; FFT_SIZE],
            ring_pos: 0,
            scratch: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            fft_scratch: vec![Complex::new(0.0, 0.0); fft_scratch_len],
            target_bands: [0.0; NUM_SPECTRUM_BANDS],
            bands: [0.0; NUM_SPECTRUM_BANDS],
            sample_rate: sr,
            decim: 1,
            decim_phase: 0,
            decim_lpf: [BiquadSection::default(); 2],
            last_update: None,
            silent_secs: 1.0,
        };
        analyzer.configure_decimation(sr);
        analyzer
    }

    fn configure_decimation(&mut self, sr: f32) {
        let new_decim = decimation_for_rate(sr);
        if new_decim != self.decim {
            self.decim = new_decim;
            self.decim_phase = 0;
            self.decim_lpf[0].reset_state();
            self.decim_lpf[1].reset_state();
            self.ring.fill(0.0);
            self.ring_pos = 0;
        }
        if self.decim > 1 {
            let eff_sr = sr / self.decim as f32;
            let fc = 0.42 * eff_sr;
            self.decim_lpf[0].set_coeffs_immediate(design_lowpass(sr, fc, BUTTERWORTH_4_Q1));
            self.decim_lpf[1].set_coeffs_immediate(design_lowpass(sr, fc, BUTTERWORTH_4_Q2));
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        if sr.is_finite() && sr > 0.0 {
            self.sample_rate = sr;
            self.configure_decimation(sr);
        }
    }

    /// Drains available samples from the SPSC ring buffer and updates the 10 band levels
    /// using frame-rate-independent exponential smoothing.
    pub fn update_from_ring(
        &mut self,
        consumer: &mut rtrb::Consumer<f32>,
        powered_on: bool,
    ) -> bool {
        let now = Instant::now();
        let dt = self
            .last_update
            .map(|prev| {
                now.duration_since(prev)
                    .as_secs_f32()
                    .clamp(1.0 / 240.0, 0.1)
            })
            .unwrap_or(1.0 / 60.0);
        self.last_update = Some(now);
        self.update_from_ring_with_dt(consumer, powered_on, dt)
    }

    pub(crate) fn update_from_ring_with_dt(
        &mut self,
        consumer: &mut rtrb::Consumer<f32>,
        powered_on: bool,
        dt: f32,
    ) -> bool {
        let available = consumer.slots();
        let mut max_sample = 0.0_f32;
        let mut pushed_to_ring = false;

        if available > 0
            && let Ok(chunk) = consumer.read_chunk(available)
        {
            let (s1, s2) = chunk.as_slices();
            let decim = self.decim;
            for &raw in s1.iter().chain(s2.iter()) {
                let v = if raw.is_finite() { raw } else { 0.0 };
                let a = v.abs();
                if a > max_sample {
                    max_sample = a;
                }
                if decim <= 1 {
                    self.ring[self.ring_pos] = v;
                    self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
                    pushed_to_ring = true;
                } else {
                    let y1 = self.decim_lpf[0].process_mono(v);
                    let y2 = self.decim_lpf[1].process_mono(y1);
                    self.decim_phase += 1;
                    if self.decim_phase >= decim {
                        self.decim_phase = 0;
                        self.ring[self.ring_pos] = y2;
                        self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
                        pushed_to_ring = true;
                    }
                }
            }
            if decim > 1 {
                self.decim_lpf[0].flush_denormals();
                self.decim_lpf[1].flush_denormals();
            }
            chunk.commit_all();
        }

        if !powered_on {
            self.silent_secs = (self.silent_secs + dt).min(10.0);
            self.target_bands = [0.0; NUM_SPECTRUM_BANDS];
        } else if pushed_to_ring {
            if max_sample > 1e-4 {
                self.silent_secs = 0.0;
            } else {
                self.silent_secs = (self.silent_secs + dt).min(10.0);
            }

            // Compute windowed FFT only when new audio samples arrived.
            for i in 0..FFT_SIZE {
                let idx = (self.ring_pos + i) % FFT_SIZE;
                self.scratch[i] = Complex::new(self.ring[idx] * self.window[i], 0.0);
            }
            self.fft
                .process_with_scratch(&mut self.scratch, &mut self.fft_scratch);

            let eff_sr = self.sample_rate / self.decim as f32;
            let bin_hz = eff_sr / FFT_SIZE as f32;
            let nyquist_bin = FFT_SIZE / 2;
            let norm = 2.0 / (FFT_SIZE as f32 * 0.5);

            for band in 0..NUM_SPECTRUM_BANDS {
                let f_lo = BAND_EDGES[band] / bin_hz;
                if f_lo >= nyquist_bin as f32 {
                    self.target_bands[band] = 0.0;
                    continue;
                }
                let lo = f_lo.max(0.5);
                let hi = (BAND_EDGES[band + 1] / bin_hz).min(nyquist_bin as f32 - 0.5);
                if hi <= lo {
                    self.target_bands[band] = 0.0;
                    continue;
                }

                let k_start = (lo - 0.5).floor().max(1.0) as usize;
                let k_end = (hi + 0.5).ceil().min((nyquist_bin - 1) as f32) as usize;

                // Non-overlapping fractional bin power integration normalized by Hann ENBW:
                // constant across octave widths (pink noise is naturally flat and SR-invariant).
                let mut sum_sq = 0.0_f32;
                for bin in k_start..=k_end {
                    let b = bin as f32;
                    let w = (hi.min(b + 0.5) - lo.max(b - 0.5)).max(0.0);
                    if w > 0.0 {
                        let mag = self.scratch[bin].norm() * norm;
                        sum_sq += w * mag * mag;
                    }
                }
                let band_amp = (sum_sq / HANN_ENBW).sqrt();
                let level = (band_amp * 1.6).powf(0.45).clamp(0.0, 1.0);
                if level.is_finite() {
                    self.target_bands[band] = level;
                }
            }
        } else {
            // No new PipeWire quantum on this display frame yet — hold targets across
            // normal quantum intervals so 30/60 Hz rendering glides smoothly.
            self.silent_secs = (self.silent_secs + dt).min(10.0);
            if self.silent_secs > SILENCE_HOLD_SECS {
                self.target_bands = [0.0; NUM_SPECTRUM_BANDS];
            }
        }

        let attack_alpha = 1.0 - (-dt / ATTACK_TAU_SECS).exp();
        let release_alpha = 1.0 - (-dt / RELEASE_TAU_SECS).exp();

        for band in 0..NUM_SPECTRUM_BANDS {
            let target = self.target_bands[band];
            let alpha = if target > self.bands[band] {
                attack_alpha
            } else {
                release_alpha
            };
            self.bands[band] += (target - self.bands[band]) * alpha;
            if self.bands[band] < 0.002 && target == 0.0 {
                self.bands[band] = 0.0;
            }
        }

        self.silent_secs < 0.8 || self.bands.iter().any(|&b| b > 0.0)
    }

    pub fn bands(&self) -> &[f32; NUM_SPECTRUM_BANDS] {
        &self.bands
    }
}
