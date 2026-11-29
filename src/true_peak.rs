//! True-peak detection after ITU-R BS.1770-4 annex 2: the signal is oversampled four times with a
//! windowed-sinc interpolator and the largest interpolated value is the true peak. Copied from
//! Open Loudness Meter, where it is checked against the EBU test signals.

use std::f64::consts::PI;

/// Taps in each phase of the interpolator. A true-peak reading at a sample depends on this
/// many samples, the newest and the ones before it.
pub const TAPS: usize = 24;

/// Finds the peaks between samples by oversampling with a windowed-sinc interpolator.
pub struct TruePeak {
    /// `phases[p][k]` is tap `p + k * factor` of the prototype low pass.
    phases: Vec<[f64; TAPS]>,
}

impl TruePeak {
    /// Oversampling factor: 4 below 192 kHz, otherwise 2. With few taps per phase, 2x leaves too
    /// wide a transition band at 96 kHz, so it stays at 4x there.
    pub fn new(sample_rate: f64) -> Self {
        let factor = if sample_rate < 192_000.0 { 4 } else { 2 };
        let len = factor * TAPS;
        let center = (len - 1) as f64 / 2.0;
        // Cut off at the original Nyquist frequency.
        let cutoff = 0.5 / factor as f64;
        let beta = 7.0;
        let mut proto: Vec<f64> = (0..len)
            .map(|n| {
                let t = n as f64 - center;
                let sinc = if t == 0.0 {
                    2.0 * cutoff
                } else {
                    (2.0 * PI * cutoff * t).sin() / (PI * t)
                };
                let r = t / (center + 1.0);
                sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta)
            })
            .collect();
        // Zero stuffing divides the level by the factor, so the filter makes it back up.
        let sum: f64 = proto.iter().sum();
        for tap in &mut proto {
            *tap *= factor as f64 / sum;
        }

        let phases = (0..factor)
            .map(|p| {
                let mut phase = [0.0; TAPS];
                for (k, tap) in phase.iter_mut().enumerate() {
                    *tap = proto[p + k * factor];
                }
                phase
            })
            .collect();
        Self { phases }
    }

    /// The largest absolute interpolated value around the middle of `history`, where
    /// `history[0]` is the newest sample.
    pub fn peak(&self, history: &[f64; TAPS]) -> f64 {
        self.phases
            .iter()
            .map(|phase| {
                phase
                    .iter()
                    .zip(history)
                    .map(|(h, x)| h * x)
                    .sum::<f64>()
                    .abs()
            })
            .fold(0.0, f64::max)
    }
}

/// The recent samples of one channel and the true peak among them.
#[derive(Clone, Copy)]
pub struct History {
    samples: [f64; TAPS],
}

impl Default for History {
    fn default() -> Self {
        Self {
            samples: [0.0; TAPS],
        }
    }
}

impl History {
    /// Adds a sample and returns the largest of its own level and the true peak around it.
    pub fn push(&mut self, detector: &TruePeak, x: f64) -> f64 {
        self.samples.copy_within(0..TAPS - 1, 1);
        self.samples[0] = x;
        detector.peak(&self.samples).max(x.abs())
    }

    pub fn reset(&mut self) {
        self.samples = [0.0; TAPS];
    }
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        term *= half / k as f64;
        sum += term * term;
        if term * term < sum * 1e-16 {
            break;
        }
    }
    sum
}
