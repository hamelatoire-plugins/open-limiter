---
status: accepted (built)
---

# Stereo link moves each channel's request towards the lowest, in dB

At 100% both channels take the lower of their two requests, so the image doesn't shift when one side peaks. At 0% each channel is limited on its own, which gets more level but can pull the image towards the quieter side. In between, each channel's request in dB moves that fraction of the way towards the lowest.

Moving towards the lowest can only lower a request, never raise it above the channel's own, so every setting keeps the ceiling ([ADR 0003](0003-hold-then-average-gain-envelope.md)).

## Consequences

- A mono input has one channel and ignores the link.
- `unlinked_channels_limit_on_their_own` checks that a quiet channel is left alone at 0% and turned down with the loud one at 100%.
