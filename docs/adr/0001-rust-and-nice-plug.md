---
status: accepted (built)
---

# Rust and nice-plug for the plugin

Open Limiter ships as VST3 and CLAP plugins for Windows, macOS and Linux, plus a standalone app. We chose Rust with [nice-plug](https://codeberg.org/RustAudio/nice-plug), the RustAudio community's maintained fork of nih-plug, and an egui editor: the same stack as the other plugins in the family, so they share their build, release and installer setup. nice-plug builds both formats and the standalone from one crate. egui redraws every frame, which suits level meters and a scrolling gain-reduction graph.

The loudness meter and the true-peak interpolator are copied from Open Loudness Meter, which already runs them on the audio thread with every buffer allocated up front.

## Considered Options

- **JUCE (C++):** the industry standard, with AU and AAX and the fewest host surprises, but C++ and a heavy framework, and none of the family's shared code.
- **nih-plug:** what the family started on, but it's no longer developed much.

## Consequences

- No native AU or AAX. The Audio Unit is the CLAP wrapped by clap-wrapper ([ADR 0011](0011-audio-unit-through-clap-wrapper.md)).
- nice-plug isn't on crates.io, so it's pinned to a git commit on Codeberg in `Cargo.toml`, the same commit as the other plugins.
- egui is a direct dependency, kept on the version nice-plug-egui uses (0.37).
