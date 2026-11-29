---
status: accepted (built)
---

# True-peak mode limits the oversampled peaks, with a 0.02 dB margin

Samples under the ceiling can still reconstruct to a waveform above it: a sine at a quarter of the sample rate, sampled 45° off its crests, peaks 3 dB above every sample. Streaming services and EBU R128 give their ceilings in dBTP for that reason, so True peak (on by default) limits the peaks between samples too.

The detector is Open Loudness Meter's BS.1770 interpolator (`src/true_peak.rs`): 4x oversampling (2x at 192 kHz and above) with 24 taps per phase. Its reading at a sample depends on that sample and the 23 before it, so in true-peak mode each request is held over those 24 samples as well as the lookahead ([ADR 0003](0003-hold-then-average-gain-envelope.md)), and the audio is delayed 23 samples more. The latency is `lookahead + 23` samples.

That bounds the gain on every sample around an inter-sample peak, but not exactly the interpolated output: the gain changes slightly across the interpolator's taps, so the output's peak between samples isn't exactly the input's times the gain. Over the test signals the worst miss without a margin was 0.0005 dB, so requests aim 0.02 dB under the ceiling, forty times that.

## Considered Options

- **Limiting at the oversampled rate and filtering back down:** the downsampling filter overshoots again, so it needs a margin anyway, and costs four times the processing.
- **A second short true-peak stage on the output:** a far smaller error, but more latency and code for a few thousandths of a dB.
- **Sample peak only:** still offered with True peak off, for the lowest latency.

## Consequences

- `true_peak_never_passes_the_ceiling` measures the output with the same interpolator for every setting and test signal, and `sample_mode_lets_inter_sample_peaks_through` shows why the mode exists. If a change to the envelope makes the gain move faster, check that the margin still holds.
- The interpolator approximates the continuous waveform. A meter with a longer filter can read a few hundredths of a dB differently.
