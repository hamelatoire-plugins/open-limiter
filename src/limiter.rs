//! The brickwall limiter (ADR 0003 and 0004).
//!
//! Each sample asks for the gain that would bring its peak down to the ceiling. That request is
//! held for the lookahead, released, then averaged over the lookahead with a moving average, and
//! the audio is delayed so the average lines up with the samples it was computed for. Because
//! every value in the average is at most the request of the sample it lands on, the gain on
//! that sample is at most its request too: the output can't pass the ceiling, and the gain
//! still moves smoothly, as a ramp that starts a lookahead early.
//!
//! In true-peak mode a request comes from the oversampled peak around a sample, which depends on
//! the [`TAPS`] samples before it, so the request is held over all of them and the latency
//! grows by the same amount.
//!
//! Everything is allocated in [`Limiter::new`], so [`Limiter::process_frame`] is safe to call
//! on the audio thread.

use crate::true_peak::{self, TruePeak, TAPS};

/// The most channels the limiter handles.
pub const MAX_CHANNELS: usize = 2;
/// The longest lookahead in milliseconds.
pub const MAX_LOOKAHEAD_MS: f32 = 10.0;

/// In true-peak mode, the request aims this far below the ceiling. The gain changes across the
/// interpolator's taps, so the peak between two output samples is not exactly the input's peak
/// times the gain; this covers the difference (see `true_peak_never_passes_the_ceiling`).
const TRUE_PEAK_MARGIN_DB: f32 = 0.02;

/// The auto release: a fast release for short peaks, and a slow envelope that settles on the
/// average gain reduction, so long stretches of limiting recover without pumping.
const AUTO_FAST_RELEASE_S: f32 = 0.04;
const AUTO_SLOW_ATTACK_S: f32 = 0.25;
const AUTO_SLOW_RELEASE_S: f32 = 1.2;

/// What the user sets, all of which can change between any two samples.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub ceiling_db: f32,
    pub release_ms: f32,
    pub auto_release: bool,
    /// 0 limits each channel on its own, 1 applies the same gain to both.
    pub link: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ceiling_db: -1.0,
            release_ms: 100.0,
            auto_release: false,
            link: 1.0,
        }
    }
}

/// The running minimum over the last `len` values, as a monotonic queue in a ring.
struct RunningMin {
    /// (time, value) pairs, with values rising from front to back.
    ring: Vec<(u64, f32)>,
    head: usize,
    count: usize,
}

impl RunningMin {
    fn new(capacity: usize) -> Self {
        Self {
            ring: vec![(0, 0.0); capacity + 2],
            head: 0,
            count: 0,
        }
    }

    fn index(&self, i: usize) -> usize {
        (self.head + i) % self.ring.len()
    }

    /// Adds the value for time `t` and returns the minimum over times `t - len + 1 ..= t`.
    fn push(&mut self, t: u64, value: f32, len: usize) -> f32 {
        while self.count > 0 && self.ring[self.index(self.count - 1)].1 >= value {
            self.count -= 1;
        }
        let back = self.index(self.count);
        self.ring[back] = (t, value);
        self.count += 1;
        while self.ring[self.head].0 + len as u64 <= t {
            self.head = (self.head + 1) % self.ring.len();
            self.count -= 1;
        }
        self.ring[self.head].1
    }

    fn reset(&mut self) {
        self.head = 0;
        self.count = 0;
    }
}

/// The moving average over the last `len` values.
struct MovingAverage {
    ring: Vec<f32>,
    pos: usize,
    sum: f64,
    /// Samples until the sum is recomputed, so rounding never builds up.
    until_refresh: usize,
}

impl MovingAverage {
    fn new(capacity: usize) -> Self {
        Self {
            ring: vec![1.0; capacity],
            pos: 0,
            sum: 0.0,
            until_refresh: 0,
        }
    }

    fn push(&mut self, value: f32, len: usize) -> f32 {
        let old = self.ring[self.pos];
        self.ring[self.pos] = value;
        self.pos = (self.pos + 1) % len;
        if self.until_refresh == 0 {
            self.sum = self.ring[..len].iter().map(|&v| v as f64).sum();
            self.until_refresh = len;
        } else {
            self.sum += value as f64 - old as f64;
        }
        self.until_refresh -= 1;
        (self.sum / len as f64) as f32
    }

    fn reset(&mut self) {
        self.ring.fill(1.0);
        self.pos = 0;
        self.until_refresh = 0;
    }
}

/// One channel's gain computer and delay.
struct Channel {
    detector: true_peak::History,
    hold: RunningMin,
    /// The released gain in dB: the manual or fast auto envelope.
    fast_db: f32,
    /// The slow auto envelope in dB.
    slow_db: f32,
    average: MovingAverage,
    delay: Vec<f32>,
}

impl Channel {
    fn reset(&mut self) {
        self.detector.reset();
        self.hold.reset();
        self.fast_db = 0.0;
        self.slow_db = 0.0;
        self.average.reset();
        self.delay.fill(0.0);
    }
}

pub struct Limiter {
    sample_rate: f32,
    channels: usize,
    true_peak: TruePeak,
    state: Vec<Channel>,
    /// The time of the newest sample.
    time: u64,
    delay_pos: usize,

    lookahead: usize,
    true_peak_mode: bool,

    /// The gain applied to the last output sample of each channel.
    gain: [f32; MAX_CHANNELS],
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-12).log10()
}

/// The factor a one-pole filter moves by per sample, for a time constant in seconds.
fn coefficient(seconds: f32, sample_rate: f32) -> f32 {
    1.0 - (-1.0 / (seconds * sample_rate).max(1.0)).exp()
}

impl Limiter {
    pub fn new(sample_rate: f32, channels: usize) -> Self {
        let channels = channels.clamp(1, MAX_CHANNELS);
        let max_lookahead = Self::lookahead_samples(sample_rate, MAX_LOOKAHEAD_MS);
        // The longest hold, average and delay: the longest lookahead plus the true-peak span.
        let max_span = max_lookahead + TAPS + 1;
        let state = (0..channels)
            .map(|_| Channel {
                detector: true_peak::History::default(),
                hold: RunningMin::new(max_span),
                fast_db: 0.0,
                slow_db: 0.0,
                average: MovingAverage::new(max_span),
                delay: vec![0.0; max_span + 1],
            })
            .collect();
        let mut limiter = Self {
            sample_rate,
            channels,
            true_peak: TruePeak::new(sample_rate as f64),
            state,
            time: 0,
            delay_pos: 0,
            lookahead: 1,
            true_peak_mode: false,
            gain: [1.0; MAX_CHANNELS],
        };
        limiter.configure(1.0, false);
        limiter
    }

    /// The lookahead in samples for a time in milliseconds, at least one sample.
    pub fn lookahead_samples(sample_rate: f32, ms: f32) -> usize {
        ((ms.clamp(0.0, MAX_LOOKAHEAD_MS) * sample_rate / 1000.0).round() as usize).max(1)
    }

    /// Sets the lookahead and the detection mode, which set the latency, and starts again from
    /// silence. Does nothing if neither changed.
    pub fn configure(&mut self, lookahead_ms: f32, true_peak_mode: bool) {
        let lookahead = Self::lookahead_samples(self.sample_rate, lookahead_ms);
        if lookahead != self.lookahead || true_peak_mode != self.true_peak_mode {
            self.lookahead = lookahead;
            self.true_peak_mode = true_peak_mode;
            self.reset();
        }
    }

    pub fn reset(&mut self) {
        for channel in &mut self.state {
            channel.reset();
        }
        self.time = 0;
        self.delay_pos = 0;
        self.gain = [1.0; MAX_CHANNELS];
    }

    /// How many samples a request has to cover: one, or the true-peak interpolator's span.
    fn span(&self) -> usize {
        if self.true_peak_mode {
            TAPS
        } else {
            1
        }
    }

    /// The delay between input and output in samples, which the host should be told.
    pub fn latency(&self) -> usize {
        self.lookahead + self.span() - 1
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The gain applied to the last output sample of a channel.
    pub fn gain(&self, channel: usize) -> f32 {
        self.gain[channel.min(self.channels - 1)]
    }

    /// Limits one sample of each channel in place. `frame` holds at least
    /// [`Limiter::channels`] samples; the outputs are the inputs a [`Limiter::latency`] ago.
    pub fn process_frame(&mut self, frame: &mut [f32], settings: &Settings) {
        let channels = self.channels;
        let ceiling = db_to_gain(settings.ceiling_db.min(0.0));
        let target = if self.true_peak_mode {
            ceiling * db_to_gain(-TRUE_PEAK_MARGIN_DB)
        } else {
            ceiling
        };

        // 1. The gain each channel asks for, in dB.
        let mut request = [0.0f32; MAX_CHANNELS];
        for ch in 0..channels {
            let x = frame[ch];
            let peak = if self.true_peak_mode {
                self.state[ch].detector.push(&self.true_peak, x as f64) as f32
            } else {
                x.abs()
            };
            request[ch] = if peak > target {
                gain_to_db(target / peak)
            } else {
                0.0
            };
        }

        // 2. Linking moves each channel's request towards the lowest one, never above its own.
        let lowest = request[..channels].iter().copied().fold(0.0, f32::min);
        let link = settings.link.clamp(0.0, 1.0);
        for r in &mut request[..channels] {
            *r += (lowest - *r) * link;
        }

        let lookahead = self.lookahead;
        let span = self.span();
        let hold_len = lookahead + span;
        let average_len = lookahead + 1;
        let delay_len = self.latency();
        let delay_size = self.state[0].delay.len();
        let read_pos = (self.delay_pos + delay_size - delay_len) % delay_size;

        let (fast_coef, slow_attack, slow_release) = if settings.auto_release {
            (
                coefficient(AUTO_FAST_RELEASE_S, self.sample_rate),
                coefficient(AUTO_SLOW_ATTACK_S, self.sample_rate),
                coefficient(AUTO_SLOW_RELEASE_S, self.sample_rate),
            )
        } else {
            (
                coefficient(settings.release_ms.max(1.0) / 1000.0, self.sample_rate),
                0.0,
                0.0,
            )
        };

        for ch in 0..channels {
            let state = &mut self.state[ch];

            // 3. Hold the request over the lookahead and the samples it covers.
            let held = state.hold.push(self.time, request[ch], hold_len);

            // 4. Release: drop at once, rise slowly. Never above the held request.
            state.fast_db = if held < state.fast_db {
                held
            } else {
                state.fast_db + (held - state.fast_db) * fast_coef
            };
            let released = if settings.auto_release {
                let coef = if held < state.slow_db {
                    slow_attack
                } else {
                    slow_release
                };
                state.slow_db += (held - state.slow_db) * coef;
                state.fast_db.min(state.slow_db)
            } else {
                state.slow_db = 0.0;
                state.fast_db
            };

            // 5. Smooth the gain into a ramp over the lookahead.
            let gain = state
                .average
                .push(db_to_gain(released), average_len)
                .min(1.0);

            // 6. Apply it to the delayed sample. The clamp only ever catches rounding.
            state.delay[self.delay_pos] = frame[ch];
            let delayed = if delay_len == 0 {
                frame[ch]
            } else {
                state.delay[read_pos]
            };
            frame[ch] = (delayed * gain).clamp(-ceiling, ceiling);
            self.gain[ch] = gain;
        }

        self.delay_pos = (self.delay_pos + 1) % delay_size;
        self.time += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const RATE: f32 = 48_000.0;

    fn db(x: f32) -> f32 {
        gain_to_db(x)
    }

    /// Runs a stereo signal through a limiter and returns the output.
    fn run(limiter: &mut Limiter, settings: &Settings, input: &[[f32; 2]]) -> Vec<[f32; 2]> {
        input
            .iter()
            .map(|&f| {
                let mut frame = f;
                limiter.process_frame(&mut frame, settings);
                frame
            })
            .collect()
    }

    fn sample_peak(signal: &[[f32; 2]]) -> f32 {
        signal
            .iter()
            .flat_map(|f| f.iter())
            .fold(0.0, |m, &x| m.max(x.abs()))
    }

    /// Runs a signal followed by silence, so the limiter lets out everything it delayed: a
    /// signal cut off mid-wave has a true peak of its own.
    fn run_through(
        limiter: &mut Limiter,
        settings: &Settings,
        input: &[[f32; 2]],
    ) -> Vec<[f32; 2]> {
        let flush = limiter.latency() + 2 * TAPS;
        let padded: Vec<[f32; 2]> = input
            .iter()
            .copied()
            .chain(std::iter::repeat_n([0.0; 2], flush))
            .collect();
        run(limiter, settings, &padded)
    }

    /// The true peak of a signal, measured with the interpolator BS.1770 describes, plus a
    /// stretch of silence so the tail is measured too.
    fn true_peak(signal: &[[f32; 2]]) -> f32 {
        let detector = TruePeak::new(RATE as f64);
        let mut worst = 0.0f64;
        for ch in 0..2 {
            let mut history = true_peak::History::default();
            for x in signal
                .iter()
                .map(|f| f[ch])
                .chain(std::iter::repeat_n(0.0, TAPS))
            {
                worst = worst.max(history.push(&detector, x as f64));
            }
        }
        worst as f32
    }

    /// A tiny deterministic noise source, so the tests don't need a crate for it.
    struct Noise(u64);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// The test signals: anything that could slip past a limiter.
    fn signals() -> Vec<(&'static str, Vec<[f32; 2]>)> {
        let n = RATE as usize;
        let mut noise = Noise(0x2545_f491_4f6c_dd1d);
        let sine = |freq: f64, amp: f64, phase: f64| -> Vec<[f32; 2]> {
            (0..n)
                .map(|i| {
                    let x = (amp * (2.0 * PI * freq * i as f64 / RATE as f64 + phase).sin()) as f32;
                    [x, x]
                })
                .collect()
        };
        vec![
            ("loud sine", sine(1000.0, 4.0, 0.0)),
            // A quarter of the sample rate, 45° off its crests: the true peak is 3 dB above
            // every sample.
            ("inter-sample sine", sine(RATE as f64 / 4.0, 2.0, PI / 4.0)),
            ("near-Nyquist sine", sine(RATE as f64 * 0.45, 3.0, 0.3)),
            (
                "noise bursts",
                (0..n)
                    .map(|i| {
                        let level = if (i / 4800) % 2 == 0 { 6.0 } else { 0.3 };
                        [noise.next() * level, noise.next() * level]
                    })
                    .collect(),
            ),
            (
                "clicks",
                (0..n)
                    .map(|i| {
                        let x = if i % 3000 == 0 { 8.0 } else { 0.0 };
                        [x, -x * 0.5]
                    })
                    .collect(),
            ),
            (
                // Alternating full-scale samples with a sign flip: the worst case for the
                // interpolator, a square wave at Nyquist over a step.
                "square edges",
                (0..n)
                    .map(|i| {
                        let x = if (i / 7) % 2 == 0 { 3.0 } else { -3.0 };
                        [x, if i % 2 == 0 { 2.0 } else { -2.0 }]
                    })
                    .collect(),
            ),
            (
                // Noise whose level jumps by up to 30 dB every few milliseconds, so the gain
                // is always moving fast.
                "level jumps",
                {
                    let mut level = 1.0f32;
                    let mut until = 0usize;
                    (0..n)
                        .map(|i| {
                            if i >= until {
                                level = 10f32.powf(noise.next() * 1.5);
                                until = i + 20 + ((noise.next() + 1.0) * 200.0) as usize;
                            }
                            [noise.next() * level, noise.next() * level]
                        })
                        .collect()
                },
            ),
            (
                "one loud channel",
                (0..n)
                    .map(|i| {
                        let x = (5.0 * (2.0 * PI * 220.0 * i as f64 / RATE as f64).sin()) as f32;
                        [x, x * 0.05]
                    })
                    .collect(),
            ),
        ]
    }

    fn all_settings() -> Vec<(Settings, f32, bool)> {
        let mut out = Vec::new();
        for ceiling_db in [0.0, -1.0, -6.0] {
            for lookahead in [1.0, 5.0, 10.0] {
                for auto_release in [false, true] {
                    for link in [0.0, 1.0] {
                        for tp in [false, true] {
                            out.push((
                                Settings {
                                    ceiling_db,
                                    release_ms: 20.0,
                                    auto_release,
                                    link,
                                },
                                lookahead,
                                tp,
                            ));
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn sample_peaks_never_pass_the_ceiling() {
        for (name, signal) in signals() {
            for (settings, lookahead, tp) in all_settings() {
                let mut limiter = Limiter::new(RATE, 2);
                limiter.configure(lookahead, tp);
                let out = run_through(&mut limiter, &settings, &signal);
                let peak = db(sample_peak(&out));
                assert!(
                    peak <= settings.ceiling_db + 1e-4,
                    "{name}, {settings:?}, {lookahead} ms, tp {tp}: sample peak {peak} dB"
                );
            }
        }
    }

    #[test]
    fn true_peak_never_passes_the_ceiling() {
        for (name, signal) in signals() {
            for (settings, lookahead, tp) in all_settings() {
                if !tp {
                    continue;
                }
                let mut limiter = Limiter::new(RATE, 2);
                limiter.configure(lookahead, true);
                let out = run_through(&mut limiter, &settings, &signal);
                let peak = db(true_peak(&out));
                assert!(
                    peak <= settings.ceiling_db + 1e-4,
                    "{name}, {settings:?}, {lookahead} ms: true peak {peak} dBTP"
                );
            }
        }
    }

    #[test]
    fn sample_mode_lets_inter_sample_peaks_through() {
        // The reason true-peak mode exists: the samples stay under the ceiling but the
        // waveform between them doesn't.
        let (_, signal) = signals().swap_remove(1);
        let mut limiter = Limiter::new(RATE, 2);
        limiter.configure(1.0, false);
        let out = run(&mut limiter, &Settings::default(), &signal);
        assert!(db(true_peak(&out)) > -1.0 + 2.0);
    }

    #[test]
    fn latency_matches_the_lookahead() {
        for (ms, tp) in [
            (1.0, false),
            (5.0, false),
            (10.0, false),
            (1.0, true),
            (5.0, true),
        ] {
            let mut limiter = Limiter::new(RATE, 2);
            limiter.configure(ms, tp);
            let lookahead = Limiter::lookahead_samples(RATE, ms);
            let expected = if tp { lookahead + TAPS - 1 } else { lookahead };
            assert_eq!(limiter.latency(), expected);

            // A quiet impulse comes out untouched, exactly a latency later.
            let mut input = vec![[0.0f32; 2]; 2000];
            input[100] = [0.25, -0.125];
            let out = run(&mut limiter, &Settings::default(), &input);
            for (i, frame) in out.iter().enumerate() {
                let want = if i == 100 + expected {
                    [0.25, -0.125]
                } else {
                    [0.0, 0.0]
                };
                assert_eq!(*frame, want, "{ms} ms, tp {tp}, sample {i}");
            }
        }
    }

    #[test]
    fn quiet_signals_pass_unchanged() {
        let mut limiter = Limiter::new(RATE, 2);
        limiter.configure(3.0, true);
        let latency = limiter.latency();
        let input: Vec<[f32; 2]> = (0..RATE as usize)
            .map(|i| {
                let x = (0.5 * (2.0 * PI * 440.0 * i as f64 / RATE as f64).sin()) as f32;
                [x, -x]
            })
            .collect();
        let out = run(&mut limiter, &Settings::default(), &input);
        for i in latency..input.len() {
            assert_eq!(out[i], input[i - latency]);
        }
    }

    #[test]
    fn limits_a_loud_sine_to_the_ceiling_and_releases() {
        let mut limiter = Limiter::new(RATE, 2);
        limiter.configure(5.0, false);
        let settings = Settings {
            ceiling_db: -3.0,
            release_ms: 50.0,
            ..Settings::default()
        };
        let loud: Vec<[f32; 2]> = (0..RATE as usize)
            .map(|i| {
                let x = (2.0 * (2.0 * PI * 100.0 * i as f64 / RATE as f64).sin()) as f32;
                [x, x]
            })
            .collect();
        let out = run(&mut limiter, &settings, &loud);
        // The loud part sits right at the ceiling.
        let tail = &out[out.len() / 2..];
        assert!((db(sample_peak(tail)) - -3.0).abs() < 0.1);
        assert!(db(limiter.gain(0)) < -8.0);

        // Half a second of quiet later, the gain is back.
        let quiet = vec![[0.1f32, 0.1]; RATE as usize / 2];
        run(&mut limiter, &settings, &quiet);
        assert!(db(limiter.gain(0)) > -0.01);
    }

    #[test]
    fn unlinked_channels_limit_on_their_own() {
        let (_, signal) = signals().swap_remove(7);
        for (link, quiet_reduced) in [(0.0, false), (1.0, true)] {
            let mut limiter = Limiter::new(RATE, 2);
            limiter.configure(2.0, false);
            let settings = Settings {
                link,
                ..Settings::default()
            };
            run(&mut limiter, &settings, &signal);
            assert_eq!(db(limiter.gain(1)) < -1.0, quiet_reduced, "link {link}");
        }
    }

    #[test]
    fn mono_works() {
        let mut limiter = Limiter::new(RATE, 1);
        limiter.configure(2.0, true);
        let mut peak = 0.0f32;
        for i in 0..RATE as usize {
            let mut frame = [(3.0 * (i as f32 * 0.05).sin()), 0.0];
            limiter.process_frame(&mut frame, &Settings::default());
            peak = peak.max(frame[0].abs());
        }
        assert!(db(peak) <= -1.0 + 1e-4);
    }

    #[test]
    fn processing_never_allocates() {
        let mut limiter = Limiter::new(96_000.0, 2);
        let (_, signal) = signals().swap_remove(3);
        nice_assert_no_alloc::assert_no_alloc(|| {
            for (ms, tp) in [(10.0, true), (1.0, false), (10.0, false)] {
                limiter.configure(ms, tp);
                for f in &signal {
                    let mut frame = *f;
                    limiter.process_frame(&mut frame, &Settings::default());
                }
            }
        });
    }
}
