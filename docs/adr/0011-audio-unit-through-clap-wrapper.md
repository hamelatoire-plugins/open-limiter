---
status: accepted (built)
---

# The Audio Unit is the CLAP wrapped by clap-wrapper

Logic and GarageBand only load Audio Units, and nice-plug doesn't build them. On macOS, CI wraps the CLAP as an AUv2 `.component` with [clap-wrapper](https://github.com/free-audio/clap-wrapper), pinned to v0.18.0 like the other plugins, and embeds the CLAP inside it so the AU needs nothing else installed. `au/CMakeLists.txt` holds the AU's identity: an effect (`aufx`) with manufacturer code `Hmlt` and subtype `Limt`. CI runs Apple's `auval` on every macOS build.

## Considered Options

- **Writing the AU in Rust:** no maintained Rust AU framework exists.
- **AAX for Pro Tools through the same wrapper, as Open Guitar Tuner does:** left out for now. It needs Avid's SDK and PACE signing secrets in CI. Add it Open Guitar Tuner's way when there's a reason to.

## Consequences

- Never change the manufacturer or subtype code: hosts save them in projects to find the plugin again.
- A clap-wrapper upgrade can change how the AU behaves, so bump the pinned tag deliberately and check `auval` and Logic.
