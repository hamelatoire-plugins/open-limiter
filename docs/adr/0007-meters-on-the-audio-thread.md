---
status: accepted (built)
---

# The meters are measured on the audio thread and read through atomics

The editor shows the input and output peaks, the gain reduction, eight seconds of their history, the output's highest true peak and its short-term and integrated loudness. All of it is measured in `process`, after the limiter, with Open Loudness Meter's BS.1770 meter (`src/meter.rs`), and handed to the editor through atomics, as in the other plugins in the family. The history is one point per 10 ms, in rings of atomics.

Measuring the output with the same true-peak interpolator the limiter uses means the readout confirms that the ceiling held.

## Consequences

- The meter and the limiter allocate everything when the sample rate is set. `processing_never_allocates` runs the limiter under the no-allocation check, and nice-plug's `assert_process_allocs` fails debug builds that allocate in `process`.
- Reset in the editor restarts the integrated loudness, the maximum true peak and the maximum gain reduction.
