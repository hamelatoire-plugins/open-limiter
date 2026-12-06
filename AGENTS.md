# Open Limiter

A brickwall limiter plugin (VST3 and CLAP, plus an Audio Unit on macOS) in Rust, built with nice-plug and egui. `README.md` covers the features, how to build it and the release process. `docs/adr/` records why things are the way they are: read the ADR before changing what it covers. An ADR marked `proposed` isn't built on `main`.

## Commands

```sh
cargo test --lib                        # ceiling, true-peak, latency, link and loudness tests
cargo xtask bundle limiter --release    # target/bundled/OpenLimiter.vst3 and .clap
cargo run --release --bin limiter-standalone -- --input-device ""
```

Check changes to the editor in a host or the standalone, since the tests only cover the processing. Listen to changes to the envelope or release on real mixes too: the tests check the ceiling and the latency, not how it sounds.

## Where things are

- `src/limiter.rs`: the limiter: requests, hold, release, moving average and delay (ADR 0003 to 0006).
- `src/true_peak.rs`: the BS.1770 4x true-peak interpolator, from Open Loudness Meter (ADR 0004).
- `src/meter.rs`: the BS.1770 loudness meter, from Open Loudness Meter (ADR 0007).
- `src/presets.rs`: the factory presets and the menu's matching (ADR 0012).
- `src/user_presets.rs`: save, load and delete user presets as JSON files (ADR 0014). It's copied unchanged from Open Lo-fi (its ADR 0016), so fix it there and copy it across, not here alone.
- `installer/`: the Windows wizard (`windows/`, ADR 0010), the macOS package (`macos/`, ADR 0013) and the Linux packages (`linux/build.sh`: .deb, .rpm and Arch, system-wide, ADR 0015).
- `src/lib.rs`: parameters, latency reporting and what the editor reads. `src/editor.rs`: the window.

## Rules the code depends on

- **No overs:** every value the moving average sees for a sample must be at most that sample's request (ADR 0003). The hold length, average length and delay in `Limiter::process_frame` and `Limiter::latency` are tied together; change one and the others follow. `sample_peaks_never_pass_the_ceiling` and `true_peak_never_passes_the_ceiling` must keep passing.
- **The reported latency is the real one:** `latency_matches_the_lookahead` checks that an impulse comes out exactly `latency()` samples later. The plugin tells the host whenever the lookahead or the true-peak mode changes.
- **Real-time safe `process`:** allocate every buffer when the sample rate is set, and never lock on the audio thread. `assert_process_allocs` fails debug builds that allocate in `process`, and `processing_never_allocates` makes the same check in the tests.
- **Saved identities are permanent:** hosts save the parameter `#[id]`s, the `user-preset` persist ID, `CLAP_ID`, `VST3_CLASS_ID`, the AU's manufacturer and subtype codes in `au/CMakeLists.txt` (ADR 0011), the installer's `AppId` (ADR 0010), the macOS package identifiers (ADR 0013) and the Linux package names (ADR 0015). Renaming one breaks every saved session or install, so add new ones beside the old ones. User preset files are saved identities too: their `values` are keyed by parameter `#[id]`s.
- **GPL-3.0-or-later:** the project's licence (ADR 0002). A new dependency needs a GPL-compatible licence.

## Pull requests

- `main` only accepts pull requests, and a ruleset requires the checks `Build windows`, `Build linux` and `Build macos-universal` by name. Renaming the build job in `.github/workflows/build.yml` means updating the ruleset. Auto-merge is on, so a pull request can be set to merge once those checks pass.
- A merged pull request publishes a release only when it has a `release:patch`, `release:minor` or `release:major` label (ADR 0009). Leave the label to the user unless they name one.
- Commit with the GitHub noreply address. The repository is public, so personal email addresses, local paths and credentials stay out of commits.
- Stage files by exact path.
- Show visible changes with screenshots in the pull request description. For changes with nothing visible, say so instead.
- After a release, `/update-website` brings `site/` up to date with it.
