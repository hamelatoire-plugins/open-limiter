//! Loudness measurement after ITU-R BS.1770-4 and EBU R128 (Tech 3341 and 3342).
//!
//! Everything is allocated in [`Meter::new`], so [`Meter::push_frame`] is safe to call on the
//! audio thread.

use crate::true_peak::{self, TruePeak};
use std::f64::consts::PI;

/// Blocks quieter than this never count towards the integrated loudness or the range.
pub const ABSOLUTE_GATE: f64 = -70.0;
/// The integrated loudness ignores blocks this far below the ungated loudness.
const INTEGRATED_RELATIVE_GATE: f64 = -10.0;
/// The loudness range ignores short-term values this far below their mean.
const RANGE_RELATIVE_GATE: f64 = -20.0;

/// The meter steps in blocks of 100 ms, so every reading updates ten times a second.
pub const STEPS_PER_SECOND: usize = 10;
const MOMENTARY_STEPS: usize = 4; // 400 ms
const SHORT_TERM_STEPS: usize = 30; // 3 s

/// The gating histograms cover -70 to +30 LUFS in steps of 0.01 LU.
const HIST_MIN: f64 = ABSOLUTE_GATE;
const HIST_STEP: f64 = 0.01;
const HIST_BINS: usize = 10_000;

pub fn energy_to_lufs(energy: f64) -> f64 {
    if energy > 0.0 {
        -0.691 + 10.0 * energy.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// A second-order filter in transposed direct form II.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// The K-weighting filter: a high shelf for the head, then a high pass, recomputed for any
/// sample rate so it matches the 48 kHz coefficients in BS.1770.
#[derive(Clone, Copy)]
struct KWeighting {
    shelf: Biquad,
    high_pass: Biquad,
}

impl KWeighting {
    fn new(sample_rate: f64) -> Self {
        let f0 = 1681.974_450_955_533;
        let gain_db = 3.999_843_853_973_347;
        let q = 0.707_175_236_955_419_6;
        let k = (PI * f0 / sample_rate).tan();
        let vh = 10f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        let shelf = Biquad {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            ..Default::default()
        };

        let f0 = 38.135_470_876_024_44;
        let q = 0.500_327_037_323_877_3;
        let k = (PI * f0 / sample_rate).tan();
        let a0 = 1.0 + k / q + k * k;
        let high_pass = Biquad {
            b0: 1.0,
            b1: -2.0,
            b2: 1.0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            ..Default::default()
        };

        Self { shelf, high_pass }
    }

    fn process(&mut self, x: f64) -> f64 {
        self.high_pass.process(self.shelf.process(x))
    }

    fn reset(&mut self) {
        self.shelf.reset();
        self.high_pass.reset();
    }
}

/// Counts gating blocks by loudness, with their summed energy, so the gated means never need
/// the blocks themselves.
struct Histogram {
    counts: Vec<u64>,
    energies: Vec<f64>,
    total: u64,
    total_energy: f64,
}

impl Histogram {
    fn new() -> Self {
        Self {
            counts: vec![0; HIST_BINS],
            energies: vec![0.0; HIST_BINS],
            total: 0,
            total_energy: 0.0,
        }
    }

    fn bin(lufs: f64) -> usize {
        (((lufs - HIST_MIN) / HIST_STEP).floor().max(0.0) as usize).min(HIST_BINS - 1)
    }

    fn bin_center(bin: usize) -> f64 {
        HIST_MIN + (bin as f64 + 0.5) * HIST_STEP
    }

    fn add(&mut self, energy: f64) {
        let lufs = energy_to_lufs(energy);
        if lufs <= ABSOLUTE_GATE {
            return;
        }
        let bin = Self::bin(lufs);
        self.counts[bin] += 1;
        self.energies[bin] += energy;
        self.total += 1;
        self.total_energy += energy;
    }

    /// The first bin that passes a gate `offset` LU below the mean of everything counted.
    fn relative_gate_bin(&self, offset: f64) -> Option<usize> {
        (self.total > 0).then(|| {
            let gate = energy_to_lufs(self.total_energy / self.total as f64) + offset;
            Self::bin(gate.max(HIST_MIN))
        })
    }

    fn integrated(&self) -> f64 {
        let Some(start) = self.relative_gate_bin(INTEGRATED_RELATIVE_GATE) else {
            return f64::NEG_INFINITY;
        };
        let count: u64 = self.counts[start..].iter().sum();
        let energy: f64 = self.energies[start..].iter().sum();
        if count == 0 {
            f64::NEG_INFINITY
        } else {
            energy_to_lufs(energy / count as f64)
        }
    }

    /// The 10th and 95th percentiles of the gated short-term loudness, as Tech 3342 defines
    /// the loudness range.
    fn range(&self) -> Option<(f64, f64)> {
        let start = self.relative_gate_bin(RANGE_RELATIVE_GATE)?;
        let count: u64 = self.counts[start..].iter().sum();
        if count < 2 {
            return None;
        }
        let percentile = |p: f64| {
            let index = ((count - 1) as f64 * p).round() as u64;
            let mut seen = 0;
            for (bin, &n) in self.counts.iter().enumerate().skip(start) {
                seen += n;
                if seen > index {
                    return Self::bin_center(bin);
                }
            }
            Self::bin_center(HIST_BINS - 1)
        };
        Some((percentile(0.10), percentile(0.95)))
    }

    fn reset(&mut self) {
        self.counts.fill(0);
        self.energies.fill(0.0);
        self.total = 0;
        self.total_energy = 0.0;
    }
}

/// Peak levels, as linear amplitudes.
#[derive(Clone, Copy, Default)]
pub struct Peaks {
    pub sample: f64,
    pub true_peak: f64,
}

pub struct Meter {
    channels: usize,
    filters: Vec<KWeighting>,
    true_peak: TruePeak,
    /// The recent samples of each channel for the true-peak interpolator, newest first.
    tp_history: Vec<true_peak::History>,

    step_len: usize,
    step_pos: usize,
    step_energy: f64,
    /// The mean energy of the last [`SHORT_TERM_STEPS`] steps, as a ring.
    steps: [f64; SHORT_TERM_STEPS],
    step_count: usize,

    integrated_hist: Histogram,
    range_hist: Histogram,

    /// The peaks of each channel since [`Meter::take_recent_peaks`] last ran.
    recent: Vec<Peaks>,
    /// The peaks of each channel since the last reset.
    max: Vec<Peaks>,

    pub momentary: f64,
    pub short_term: f64,
    pub integrated: f64,
    pub momentary_max: f64,
    pub short_term_max: f64,
    /// The loudness range in LU, and the short-term loudness at its ends.
    pub range: Option<(f64, f64)>,
}

impl Meter {
    pub fn new(sample_rate: f32, channels: usize) -> Self {
        let sample_rate = sample_rate as f64;
        let channels = channels.max(1);
        Self {
            channels,
            filters: vec![KWeighting::new(sample_rate); channels],
            true_peak: TruePeak::new(sample_rate),
            tp_history: vec![true_peak::History::default(); channels],
            step_len: ((sample_rate / STEPS_PER_SECOND as f64).round() as usize).max(1),
            step_pos: 0,
            step_energy: 0.0,
            steps: [0.0; SHORT_TERM_STEPS],
            step_count: 0,
            integrated_hist: Histogram::new(),
            range_hist: Histogram::new(),
            recent: vec![Peaks::default(); channels],
            max: vec![Peaks::default(); channels],
            momentary: f64::NEG_INFINITY,
            short_term: f64::NEG_INFINITY,
            integrated: f64::NEG_INFINITY,
            momentary_max: f64::NEG_INFINITY,
            short_term_max: f64::NEG_INFINITY,
            range: None,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
        for h in &mut self.tp_history {
            h.reset();
        }
        self.step_pos = 0;
        self.step_energy = 0.0;
        self.steps = [0.0; SHORT_TERM_STEPS];
        self.step_count = 0;
        self.integrated_hist.reset();
        self.range_hist.reset();
        self.recent.fill(Peaks::default());
        self.max.fill(Peaks::default());
        self.momentary = f64::NEG_INFINITY;
        self.short_term = f64::NEG_INFINITY;
        self.integrated = f64::NEG_INFINITY;
        self.momentary_max = f64::NEG_INFINITY;
        self.short_term_max = f64::NEG_INFINITY;
        self.range = None;
    }

    /// Measures one sample from each channel. Returns true when a 100 ms step ends, which is
    /// when the readings change.
    pub fn push_frame(&mut self, frame: impl IntoIterator<Item = f32>) -> bool {
        for (ch, x) in frame.into_iter().take(self.channels).enumerate() {
            let x = x as f64;
            // Every channel of a mono or stereo layout weighs 1.0 in BS.1770.
            let y = self.filters[ch].process(x);
            self.step_energy += y * y;

            let sample = x.abs();
            let true_peak = self.tp_history[ch].push(&self.true_peak, x);
            for peaks in [&mut self.recent[ch], &mut self.max[ch]] {
                peaks.sample = peaks.sample.max(sample);
                peaks.true_peak = peaks.true_peak.max(true_peak);
            }
        }

        self.step_pos += 1;
        if self.step_pos < self.step_len {
            return false;
        }
        let energy = self.step_energy / self.step_len as f64;
        self.step_pos = 0;
        self.step_energy = 0.0;
        self.end_step(energy);
        true
    }

    fn end_step(&mut self, energy: f64) {
        self.steps[self.step_count % SHORT_TERM_STEPS] = energy;
        self.step_count += 1;

        if self.step_count >= MOMENTARY_STEPS {
            let e = self.mean_of_last(MOMENTARY_STEPS);
            self.momentary = energy_to_lufs(e);
            self.momentary_max = self.momentary_max.max(self.momentary);
            // Momentary blocks overlap by 75%, which is what the integrated gating uses.
            self.integrated_hist.add(e);
            self.integrated = self.integrated_hist.integrated();
        }
        if self.step_count >= SHORT_TERM_STEPS {
            let e = self.mean_of_last(SHORT_TERM_STEPS);
            self.short_term = energy_to_lufs(e);
            self.short_term_max = self.short_term_max.max(self.short_term);
            self.range_hist.add(e);
            self.range = self.range_hist.range();
        }
    }

    fn mean_of_last(&self, n: usize) -> f64 {
        (0..n)
            .map(|i| self.steps[(self.step_count - 1 - i) % SHORT_TERM_STEPS])
            .sum::<f64>()
            / n as f64
    }

    /// The peaks of a channel since this was last called.
    pub fn take_recent_peaks(&mut self, channel: usize) -> Peaks {
        std::mem::take(&mut self.recent[channel])
    }

    /// The peaks of a channel since the last reset.
    pub fn max_peaks(&self, channel: usize) -> Peaks {
        self.max[channel]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn db_to_amp(db: f64) -> f64 {
        10f64.powf(db / 20.0)
    }

    fn amp_to_db(amp: f64) -> f64 {
        20.0 * amp.log10()
    }

    /// Feeds a stereo sine with the same signal in both channels.
    fn sine(meter: &mut Meter, rate: f32, freq: f64, db: f64, seconds: f64, phase: &mut f64) {
        let amp = db_to_amp(db);
        let n = (seconds * rate as f64).round() as usize;
        for _ in 0..n {
            let x = (amp * phase.sin()) as f32;
            meter.push_frame([x, x]);
            *phase += 2.0 * PI * freq / rate as f64;
        }
    }

    fn assert_near(actual: f64, expected: f64, tolerance: f64, what: &str) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{what}: expected {expected} ± {tolerance}, got {actual}"
        );
    }

    // EBU Tech 3341 case 1: a stereo 1 kHz sine at -23 dBFS reads -23 LUFS.
    #[test]
    fn reference_tone_reads_minus_23() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut meter = Meter::new(rate, 2);
            let mut phase = 0.0;
            sine(&mut meter, rate, 1000.0, -23.0, 20.0, &mut phase);
            assert_near(meter.momentary, -23.0, 0.1, "momentary");
            assert_near(meter.short_term, -23.0, 0.1, "short-term");
            assert_near(meter.integrated, -23.0, 0.1, "integrated");
        }
    }

    #[test]
    fn mono_reads_3_db_below_stereo() {
        let mut meter = Meter::new(RATE, 1);
        let amp = db_to_amp(-23.0);
        for n in 0..(RATE as usize * 5) {
            let x = (amp * (2.0 * PI * 1000.0 * n as f64 / RATE as f64).sin()) as f32;
            meter.push_frame([x]);
        }
        assert_near(meter.integrated, -26.01, 0.1, "integrated");
    }

    // EBU Tech 3341 case 3: the relative gate drops the quiet parts.
    #[test]
    fn relative_gate_ignores_quiet_parts() {
        let mut meter = Meter::new(RATE, 2);
        let mut phase = 0.0;
        sine(&mut meter, RATE, 1000.0, -36.0, 10.0, &mut phase);
        sine(&mut meter, RATE, 1000.0, -23.0, 60.0, &mut phase);
        sine(&mut meter, RATE, 1000.0, -36.0, 10.0, &mut phase);
        assert_near(meter.integrated, -23.0, 0.1, "integrated");
    }

    // EBU Tech 3341 case 5: the absolute gate drops the silence.
    #[test]
    fn absolute_gate_ignores_silence() {
        let mut meter = Meter::new(RATE, 2);
        let mut phase = 0.0;
        sine(&mut meter, RATE, 1000.0, -26.0, 20.0, &mut phase);
        sine(&mut meter, RATE, 1000.0, -200.0, 20.0, &mut phase);
        sine(&mut meter, RATE, 1000.0, -26.0, 20.0, &mut phase);
        assert_near(meter.integrated, -26.0, 0.1, "integrated");
    }

    // EBU Tech 3342 case 1: 20 s at -20 dBFS, then 20 s at -30 dBFS, is a range of 10 LU.
    #[test]
    fn loudness_range_of_two_levels() {
        let mut meter = Meter::new(RATE, 2);
        let mut phase = 0.0;
        sine(&mut meter, RATE, 1000.0, -20.0, 20.0, &mut phase);
        sine(&mut meter, RATE, 1000.0, -30.0, 20.0, &mut phase);
        let (low, high) = meter.range.expect("a range");
        assert_near(high - low, 10.0, 1.0, "loudness range");
    }

    #[test]
    fn steady_tone_has_no_range() {
        let mut meter = Meter::new(RATE, 2);
        let mut phase = 0.0;
        sine(&mut meter, RATE, 1000.0, -18.0, 15.0, &mut phase);
        let (low, high) = meter.range.expect("a range");
        assert_near(high - low, 0.0, 0.1, "loudness range");
    }

    // A sine at a quarter of the sample rate, sampled 45° off its crests, peaks 3 dB above
    // its samples.
    #[test]
    fn true_peak_finds_the_peaks_between_samples() {
        for rate in [44_100.0f32, 48_000.0, 96_000.0] {
            let mut meter = Meter::new(rate, 2);
            let quarter = rate as f64 / 4.0;
            for n in 0..(rate as usize) {
                let x =
                    (0.5 * (2.0 * PI * quarter * n as f64 / rate as f64 + PI / 4.0).sin()) as f32;
                meter.push_frame([x, x]);
            }
            let peaks = meter.max_peaks(0);
            assert_near(amp_to_db(peaks.sample), -9.03, 0.05, "sample peak");
            assert_near(amp_to_db(peaks.true_peak), -6.02, 0.3, "true peak");
        }
    }

    #[test]
    fn true_peak_matches_a_low_tone() {
        let mut meter = Meter::new(RATE, 2);
        let mut phase = 0.0;
        sine(&mut meter, RATE, 997.0, -6.0, 2.0, &mut phase);
        assert_near(
            amp_to_db(meter.max_peaks(0).true_peak),
            -6.0,
            0.05,
            "true peak",
        );
    }

    #[test]
    fn reset_clears_everything() {
        let mut meter = Meter::new(RATE, 2);
        let mut phase = 0.0;
        sine(&mut meter, RATE, 1000.0, -10.0, 5.0, &mut phase);
        meter.reset();
        assert_eq!(meter.integrated, f64::NEG_INFINITY);
        assert_eq!(meter.momentary_max, f64::NEG_INFINITY);
        assert!(meter.range.is_none());
        assert_eq!(meter.max_peaks(1).true_peak, 0.0);
    }
}
