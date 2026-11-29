---
status: accepted (built)
---

# The gain is a held request smoothed by a moving average over the lookahead

A brickwall limiter must never let a sample past the ceiling, but a gain that jumps to the needed value distorts. `src/limiter.rs` gets both with a lookahead:

1. Each sample asks for the gain that brings its peak down to the ceiling (1 if it's already under).
2. A running minimum holds each request for `lookahead + 1` samples.
3. A release envelope lets the gain drop at once and rise at the Release time ([ADR 0005](0005-auto-release.md)). It never rises above the held request.
4. A moving average over `lookahead + 1` samples turns each drop into a straight ramp.
5. The audio is delayed by the lookahead, so the ramp ends on the sample that asked for it.

Every value in the average that lands on a sample came from a hold window containing that sample's request, so the average, and the gain applied to the sample, is at most that request. The output is the delayed input times that gain, so it can't pass the ceiling. A final clamp to the ceiling only ever catches float rounding. Below the ceiling every request is exactly 1, so quiet material passes bit for bit, a latency late.

The minimum is a monotonic queue and the average a running sum (recomputed from scratch once per window so rounding can't build up), so each sample costs the same whatever the lookahead.

## Considered Options

- **A one-pole attack on the gain:** the usual compressor design, but it overshoots unless the attack is instant, and an instant attack distorts.
- **Soft clipping after a looser limiter:** cheap, but it adds harmonics to every peak and can't promise a true-peak ceiling.

## Consequences

- The latency is the lookahead (plus the true-peak span, [ADR 0004](0004-true-peak-detection.md)), reported to the host whenever it changes. Lookahead and True peak aren't automatable, since hosts only pick up a new latency between buffers.
- `sample_peaks_never_pass_the_ceiling` runs loud sines, an inter-sample sine, noise bursts, clicks, square edges, fast level jumps and one-sided material through every combination of ceiling, lookahead, release mode, link and detection mode. `latency_matches_the_lookahead` checks that an impulse comes out exactly a reported latency later. Keep both passing.
