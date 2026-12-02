use nice_plug::prelude::*;
use nice_plug_egui::EguiEditorState;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

mod editor;
pub mod limiter;
pub mod meter;
pub mod presets;
pub mod true_peak;
pub mod user_presets;

use limiter::{Limiter, Settings, MAX_LOOKAHEAD_MS};
use meter::Meter;

/// The level graph keeps one point per 10 ms.
pub const HISTORY_PER_SECOND: usize = 100;
/// Eight seconds of history.
pub const HISTORY_LEN: usize = 8 * HISTORY_PER_SECOND;

/// Levels over time, as rings the audio thread writes and the editor reads. Levels are linear.
pub struct History {
    /// The input peak after the gain, before limiting.
    pub input: Box<[AtomicF32]>,
    pub output: Box<[AtomicF32]>,
    /// The lowest gain the limiter applied, as a linear factor.
    pub gain: Box<[AtomicF32]>,
    /// How many points were written. Point `i` is at `i % HISTORY_LEN`.
    pub written: AtomicUsize,
}

impl History {
    fn new() -> Self {
        let ring = |v: f32| (0..HISTORY_LEN).map(|_| AtomicF32::new(v)).collect();
        Self {
            input: ring(0.0),
            output: ring(0.0),
            gain: ring(1.0),
            written: AtomicUsize::new(0),
        }
    }

    fn clear(&self) {
        self.written.store(0, Ordering::Release);
    }
}

/// What the audio thread hands to the editor. Peaks and gains are linear, loudness in LUFS.
pub struct Shared {
    /// Peaks since the editor last took them, which it does by swapping in zero.
    pub recent_input: [AtomicF32; 2],
    pub recent_output: [AtomicF32; 2],
    /// The lowest gain since the editor last took it, which it does by swapping in one.
    pub recent_gain: [AtomicF32; 2],
    /// The highest output true peak and the deepest gain reduction since the last reset.
    pub max_true_peak: AtomicF32,
    pub min_gain: AtomicF32,

    pub short_term: AtomicF32,
    pub integrated: AtomicF32,

    pub channels: AtomicUsize,
    pub latency_samples: AtomicU32,
    pub sample_rate: AtomicF32,
    pub history: History,
    /// The editor sets this to have the audio thread reset the loudness and the maxima.
    pub reset_requested: AtomicBool,
}

impl Shared {
    fn new() -> Self {
        let zero = || AtomicF32::new(0.0);
        let one = || AtomicF32::new(1.0);
        Self {
            recent_input: [zero(), zero()],
            recent_output: [zero(), zero()],
            recent_gain: [one(), one()],
            max_true_peak: zero(),
            min_gain: one(),
            short_term: AtomicF32::new(f32::NEG_INFINITY),
            integrated: AtomicF32::new(f32::NEG_INFINITY),
            channels: AtomicUsize::new(2),
            latency_samples: AtomicU32::new(0),
            sample_rate: AtomicF32::new(48_000.0),
            history: History::new(),
            reset_requested: AtomicBool::new(false),
        }
    }

    fn clear(&self) {
        for ch in 0..2 {
            self.recent_input[ch].store(0.0, Ordering::Relaxed);
            self.recent_output[ch].store(0.0, Ordering::Relaxed);
            self.recent_gain[ch].store(1.0, Ordering::Relaxed);
        }
        self.max_true_peak.store(0.0, Ordering::Relaxed);
        self.min_gain.store(1.0, Ordering::Relaxed);
        self.short_term.store(f32::NEG_INFINITY, Ordering::Relaxed);
        self.integrated.store(f32::NEG_INFINITY, Ordering::Relaxed);
        self.history.clear();
    }
}

/// One point of the level graph, gathered over 10 ms.
#[derive(Clone, Copy)]
struct Point {
    input: f32,
    output: f32,
    gain: f32,
    samples: usize,
}

impl Default for Point {
    fn default() -> Self {
        Self {
            input: 0.0,
            output: 0.0,
            gain: 1.0,
            samples: 0,
        }
    }
}

pub struct OpenLimiter {
    params: Arc<LimiterParams>,
    editor_state: Arc<EguiEditorState>,
    shared: Arc<Shared>,
    /// Created in `activate()`, once the sample rate and channel count are known.
    limiter: Option<Limiter>,
    meter: Option<Meter>,
    point: Point,
    point_len: usize,
}

#[derive(Params)]
pub struct LimiterParams {
    /// Gain before the limiter, which drives it harder.
    #[id = "gain"]
    pub gain: FloatParam,

    /// The level the output never passes.
    #[id = "ceiling"]
    pub ceiling: FloatParam,

    /// How early the limiter starts turning down before a peak. Sets the latency.
    #[id = "lookahead"]
    pub lookahead: FloatParam,

    #[id = "release"]
    pub release: FloatParam,

    /// Picks the release from the material instead of the Release knob.
    #[id = "auto-release"]
    pub auto_release: BoolParam,

    /// How much the channels share one gain.
    #[id = "link"]
    pub link: FloatParam,

    /// Limits the peaks between samples too. Adds latency.
    #[id = "true-peak"]
    pub true_peak: BoolParam,

    /// The user preset last loaded or saved, so the menu still shows it after the editor or
    /// the project is reopened (ADR 0016).
    #[persist = "user-preset"]
    pub user_preset: Arc<RwLock<String>>,
}

pub const GAIN_MIN_DB: f32 = -12.0;
pub const GAIN_MAX_DB: f32 = 24.0;
pub const CEILING_MIN_DB: f32 = -12.0;

impl Default for LimiterParams {
    fn default() -> Self {
        Self {
            gain: FloatParam::new(
                "Gain",
                0.0,
                FloatRange::Linear {
                    min: GAIN_MIN_DB,
                    max: GAIN_MAX_DB,
                },
            )
            .with_step_size(0.1)
            .with_smoother(SmoothingStyle::Linear(20.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            ceiling: FloatParam::new(
                "Ceiling",
                -1.0,
                FloatRange::Linear {
                    min: CEILING_MIN_DB,
                    max: 0.0,
                },
            )
            .with_step_size(0.1)
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            // Changing it changes the latency, which hosts only pick up between buffers, so it
            // isn't automatable.
            lookahead: FloatParam::new(
                "Lookahead",
                3.0,
                FloatRange::Linear {
                    min: 1.0,
                    max: MAX_LOOKAHEAD_MS,
                },
            )
            .with_step_size(0.1)
            .with_unit(" ms")
            .with_value_to_string(formatters::v2s_f32_rounded(1))
            .non_automatable(),
            release: FloatParam::new(
                "Release",
                100.0,
                FloatRange::Skewed {
                    min: 1.0,
                    max: 1000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_step_size(0.1)
            .with_unit(" ms")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            auto_release: BoolParam::new("Auto release", true),
            link: FloatParam::new(
                "Stereo link",
                1.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0))
            .with_string_to_value(formatters::s2v_f32_percentage()),
            true_peak: BoolParam::new("True peak", true).non_automatable(),
            user_preset: Arc::new(RwLock::new(String::new())),
        }
    }
}

impl LimiterParams {
    fn settings(&self) -> Settings {
        Settings {
            ceiling_db: self.ceiling.value(),
            release_ms: self.release.value(),
            auto_release: self.auto_release.value(),
            link: self.link.value(),
        }
    }
}

impl Default for OpenLimiter {
    fn default() -> Self {
        Self {
            params: Arc::new(LimiterParams::default()),
            editor_state: editor::default_state(),
            shared: Arc::new(Shared::new()),
            limiter: None,
            meter: None,
            point: Point::default(),
            point_len: 480,
        }
    }
}

impl OpenLimiter {
    /// Applies the lookahead and mode, and tells the host the latency if it changed.
    fn configure(&mut self, set_latency: impl Fn(u32)) {
        let Some(limiter) = self.limiter.as_mut() else {
            return;
        };
        limiter.configure(self.params.lookahead.value(), self.params.true_peak.value());
        let latency = limiter.latency() as u32;
        if self.shared.latency_samples.swap(latency, Ordering::Relaxed) != latency {
            set_latency(latency);
        }
    }
}

impl Plugin for OpenLimiter {
    const NAME: &'static str = "Open Limiter";
    const VENDOR: &'static str = "hamelatoire";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    type Editor = editor::Editor;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(
            self.editor_state.clone(),
            self.params.clone(),
            self.shared.clone(),
        )
    }

    fn activate(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        let channels = audio_io_layout
            .main_input_channels
            .map_or(2, |c| c.get() as usize)
            .min(2);
        let rate = buffer_config.sample_rate;
        self.limiter = Some(Limiter::new(rate, channels));
        self.meter = Some(Meter::new(rate, channels));
        self.point = Point::default();
        self.point_len = (rate as usize / HISTORY_PER_SECOND).max(1);
        self.shared.channels.store(channels, Ordering::Relaxed);
        self.shared.sample_rate.store(rate, Ordering::Relaxed);
        self.shared.clear();
        // Always tell the host the latency here, whatever it was before.
        self.shared
            .latency_samples
            .store(u32::MAX, Ordering::Relaxed);
        self.configure(|l| context.set_latency_samples(l));
        true
    }

    fn reset(&mut self) {
        if let Some(limiter) = self.limiter.as_mut() {
            limiter.reset();
        }
        if let Some(meter) = self.meter.as_mut() {
            meter.reset();
        }
        self.point = Point::default();
        self.shared.clear();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.configure(|l| context.set_latency_samples(l));
        let (Some(limiter), Some(meter)) = (self.limiter.as_mut(), self.meter.as_mut()) else {
            return ProcessStatus::Normal;
        };
        let shared = &*self.shared;

        if shared.reset_requested.swap(false, Ordering::Relaxed) {
            meter.reset();
            shared.max_true_peak.store(0.0, Ordering::Relaxed);
            shared.min_gain.store(1.0, Ordering::Relaxed);
        }

        let settings = self.params.settings();
        let channels = limiter.channels();
        let mut input_peak = [0.0f32; 2];
        let mut output_peak = [0.0f32; 2];
        let mut lowest_gain = [1.0f32; 2];
        let mut frame = [0.0f32; 2];
        let mut frame_in = [0.0f32; 2];

        for mut samples in buffer.iter_samples() {
            let gain = util::db_to_gain(self.params.gain.smoothed.next());
            for (ch, s) in samples.iter_mut().take(channels).enumerate() {
                frame[ch] = *s * gain;
                frame_in[ch] = frame[ch].abs();
                input_peak[ch] = input_peak[ch].max(frame_in[ch]);
            }
            limiter.process_frame(&mut frame, &settings);
            for (ch, s) in samples.iter_mut().take(channels).enumerate() {
                *s = frame[ch];
                output_peak[ch] = output_peak[ch].max(frame[ch].abs());
                lowest_gain[ch] = lowest_gain[ch].min(limiter.gain(ch));
            }
            if meter.push_frame(frame[..channels].iter().copied()) {
                shared
                    .short_term
                    .store(meter.short_term as f32, Ordering::Relaxed);
                shared
                    .integrated
                    .store(meter.integrated as f32, Ordering::Relaxed);
            }

            let point = &mut self.point;
            for ch in 0..channels {
                point.input = point.input.max(frame_in[ch]);
                point.output = point.output.max(frame[ch].abs());
                point.gain = point.gain.min(limiter.gain(ch));
            }
            point.samples += 1;
            if point.samples >= self.point_len {
                let history = &shared.history;
                let i = history.written.load(Ordering::Relaxed);
                let slot = i % HISTORY_LEN;
                history.input[slot].store(point.input, Ordering::Relaxed);
                history.output[slot].store(point.output, Ordering::Relaxed);
                history.gain[slot].store(point.gain, Ordering::Relaxed);
                history.written.store(i + 1, Ordering::Release);
                *point = Point::default();
            }
        }

        for ch in 0..2 {
            // A mono input shows the same levels on both bars.
            let src = ch.min(channels - 1);
            shared.recent_input[ch].fetch_max(input_peak[src], Ordering::Relaxed);
            shared.recent_output[ch].fetch_max(output_peak[src], Ordering::Relaxed);
            shared.recent_gain[ch].fetch_min(lowest_gain[src], Ordering::Relaxed);
        }
        let true_peak = (0..channels)
            .map(|ch| meter.max_peaks(ch).true_peak as f32)
            .fold(0.0, f32::max);
        shared.max_true_peak.store(true_peak, Ordering::Relaxed);
        let lowest = lowest_gain[..channels].iter().copied().fold(1.0, f32::min);
        shared.min_gain.fetch_min(lowest, Ordering::Relaxed);

        ProcessStatus::Normal
    }
}

impl ClapPlugin for OpenLimiter {
    const CLAP_ID: &'static str = "com.hamelatoire.limiter";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("A brickwall limiter with lookahead and true-peak detection");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Limiter,
        ClapFeature::Mastering,
        ClapFeature::Mono,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for OpenLimiter {
    const VST3_CLASS_ID: [u8; 16] = *b"HamelatoireLimtr";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Fx,
        Vst3SubCategory::Dynamics,
        Vst3SubCategory::Mastering,
    ];
}

nice_export_clap!(OpenLimiter);
nice_export_vst3!(OpenLimiter);

#[cfg(test)]
mod tests {
    use super::*;

    /// Sets every parameter a preset sets, the way a host does.
    fn load(params: &LimiterParams, preset: &presets::Preset) {
        for (id, ptr, _) in params.param_map() {
            // SAFETY: the parameters outlive the call, and nothing else reads them meanwhile.
            unsafe {
                if let Some(t) = preset.target(&id, ptr) {
                    ptr._internal_set_normalized_value(t);
                }
            }
        }
    }

    #[test]
    fn nan_free_through_every_preset() {
        for preset in &presets::PRESETS {
            let params = LimiterParams::default();
            load(&params, preset);
            let settings = params.settings();
            let ceiling = util::db_to_gain(settings.ceiling_db);
            let gain = util::db_to_gain(params.gain.value());
            let mut limiter = Limiter::new(48_000.0, 2);
            limiter.configure(params.lookahead.value(), params.true_peak.value());
            let mut deepest = 1.0f32;
            // A loud tone with bursts and quiet stretches, so every preset limits and releases.
            for i in 0..96_000 {
                let burst = if (i / 6_000) % 2 == 0 { 1.0 } else { 0.05 };
                let x = burst * (i as f32 * 0.03).sin();
                let mut frame = [x * gain, -0.7 * x * gain];
                limiter.process_frame(&mut frame, &settings);
                assert!(
                    frame
                        .iter()
                        .all(|v| v.is_finite() && v.abs() <= ceiling * 1.0001),
                    "{}: {frame:?} at {i}",
                    preset.name
                );
                deepest = deepest.min(limiter.gain(0));
            }
            assert!(deepest < 0.99, "{} never limits", preset.name);
        }
    }

    #[test]
    fn presets_name_real_parameters_in_range() {
        let params = LimiterParams::default();
        let map = params.param_map();
        let names: Vec<_> = presets::PRESETS.iter().map(|p| p.name).collect();
        let unique: std::collections::BTreeSet<_> = names.iter().collect();
        assert_eq!(names.len(), unique.len(), "{names:?}");
        for preset in &presets::PRESETS {
            for &(id, plain) in preset.values {
                assert!(
                    !presets::KEPT.contains(&id),
                    "{}: sets kept {id}",
                    preset.name
                );
                let (_, ptr, _) = map
                    .iter()
                    .find(|(i, _, _)| i == id)
                    .unwrap_or_else(|| panic!("{}: no parameter {id}", preset.name));
                let back = unsafe { ptr.preview_plain(ptr.preview_normalized(plain)) };
                assert!(
                    (back - plain).abs() <= plain.abs() * 1e-3 + 1e-3,
                    "{}: {id} = {plain} comes back as {back}",
                    preset.name
                );
            }
        }
    }

    #[test]
    fn an_applied_preset_is_recognised_until_a_knob_moves() {
        let params = LimiterParams::default();
        assert!(presets::current(&params).is_none());
        for preset in &presets::PRESETS {
            load(&params, preset);
            assert_eq!(presets::current(&params).map(|p| p.name), Some(preset.name));
        }
        let ptr = params.ceiling.as_ptr();
        unsafe { ptr._internal_set_normalized_value(ptr.preview_normalized(-7.7)) };
        assert!(presets::current(&params).is_none());
    }
}
