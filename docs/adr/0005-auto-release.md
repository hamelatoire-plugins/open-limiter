---
status: accepted (built)
---

# Auto release follows a fast and a slow envelope

One release time can't suit everything: a short one makes long stretches of limiting pump and distort the bass, a long one ducks the music for seconds after one stray peak. Auto release (on by default) runs two envelopes on the held gain request, in dB:

- a **fast** one that drops at once and recovers in 40 ms, for short peaks;
- a **slow** one that falls over 250 ms and recovers over 1.2 s, which settles on the average gain reduction during long stretches of limiting.

The gain follows whichever is lower. After a lone peak the slow envelope has barely moved, so the gain recovers fast. After a dense passage the slow envelope holds it down and lets it back up gently. With Auto release off, the fast envelope recovers at the Release time (1 ms to 1 s) and the slow one is unused.

Both only ever sit at or below the held request, so the guarantee in [ADR 0003](0003-hold-then-average-gain-envelope.md) holds in either mode.

## Consequences

- The auto time constants are at the top of `src/limiter.rs`. Change them by ear on real mixes: the tests only check the ceiling and that the gain recovers.
