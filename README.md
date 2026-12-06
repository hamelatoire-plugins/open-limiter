# Open Limiter

A brickwall limiter for mixes and masters, in VST3 and CLAP formats (plus Audio Unit on macOS),
written in Rust with [nice-plug](https://codeberg.org/RustAudio/nice-plug) and egui.

<img src="docs/screenshots/plugin.png" alt="Open Limiter limiting a drum and bass loop to a -1 dBTP ceiling: the input peaks rise above the ceiling, the output stops at it, and the gain reduction hangs from the top of the graph" width="720">

- **Gain** from -12 to +24 dB before the limiter, to make the track louder.
- **Ceiling** from -12 to 0 dB. The output never goes past it.
- **True peak** mode (on by default) also limits the peaks between samples, found by
  oversampling 4x as ITU-R BS.1770 describes, so the ceiling holds in dBTP.
- **Lookahead** from 1 to 10 ms. The gain turns down in a smooth ramp that starts before each
  peak, instead of jumping. The plugin reports the latency to the host, which keeps the track in
  time: the lookahead, plus half a millisecond in true-peak mode.
- **Release** from 1 ms to 1 s, or **Auto release**, which recovers fast after short peaks and
  slowly after long stretches of limiting.
- **Stereo link** from 0 to 100%: both channels turned down together, each on its own, or in
  between.
- Input, output and gain-reduction meters, an eight-second graph of the input, output and gain
  reduction, the output's highest true peak, and its short-term and integrated loudness in LUFS.
- **Presets** in the header: Safety Peak Catch, Streaming Master, Loud Master, Drum Bus Smash,
  Vocal Peak Control, Bass Leveler and Wide Mix Bus. Hover one to see what it's for. Picking one
  sets every control and can be undone in the host. The menu shows Custom once a knob moves.
- **User presets** in the same menu: save the current settings under a name, load them later, and
  delete them. Each one is a JSON file in `Documents\Hamelatoire\Open Limiter\Presets` on Windows,
  `~/Documents/Hamelatoire/Open Limiter/Presets` on Linux, or
  `~/Library/Audio/Presets/Hamelatoire/Open Limiter/Presets` on macOS. The Folder button opens it.
  See [ADR 0014](docs/adr/0014-user-presets.md).
- Mono or stereo. Drag a knob up or down to turn it, hold Shift for fine steps, and double-click
  to reset it.

## How it works

Each sample asks for the gain that brings its peak down to the ceiling. `src/limiter.rs` holds
that request for the lookahead, lets it recover at the release time, then averages it over the
lookahead, which turns each drop into a straight ramp. The audio is delayed by the lookahead so
each ramp ends on the sample that asked for it. Every value in that average is at most the
sample's own request, so the output can't pass the ceiling. In true-peak mode the requests come
from the oversampled peaks, and are held across the samples each one depends on. Everything is
allocated before playback starts, so the audio thread never allocates.

Decisions behind the design, and the alternatives that were turned down, are recorded in
[`docs/adr/`](docs/adr). Check there before changing how something works. An ADR marked
`proposed` isn't built on `main` yet.

## Building

```sh
cargo xtask bundle limiter --release
```

This writes `target/bundled/OpenLimiter.vst3` and `OpenLimiter.clap`. On Windows, copy them to
`C:\Program Files\Common Files\VST3` and `C:\Program Files\Common Files\CLAP`, or use the
installer below.

Every push to `main` and every pull request is built for Windows, Linux and macOS (universal:
Apple Silicon and Intel) by `.github/workflows/build.yml`. The bundles are attached to each run
as artifacts. A pull request that only changes the website or documentation (`site/`, `docs/`,
`.claude/`, `.github/workflows/pages.yml` or any `.md` file) skips the build steps, so its
required checks pass at once.

The macOS build also has `OpenLimiter.component`, an Audio Unit for Logic, GarageBand and other
hosts that only load Audio Units. It's the CLAP wrapped with
[clap-wrapper](https://github.com/free-audio/clap-wrapper), with the CLAP inside it, so it works
on its own. To build it on a Mac, run `./au/build.sh` after
`cargo xtask bundle-universal limiter --release`. CI checks it with Apple's `auval`.

The macOS builds aren't signed, so macOS blocks them at first. After copying them to
`~/Library/Audio/Plug-Ins/VST3`, `~/Library/Audio/Plug-Ins/CLAP` and
`~/Library/Audio/Plug-Ins/Components`, clear the quarantine flag with
`xattr -dr com.apple.quarantine` on each bundle.

There's also a standalone app:

```sh
cargo run --release --bin limiter-standalone -- --input-device ""
```

An empty `--input-device` lists the available inputs. Pass one of the names to limit it. If
WASAPI complains about the buffer size, pass `--sample-rate` and `--period-size` to match the
interface, such as `--sample-rate 44100 --period-size 1024`.

### Installing on Windows with the wizard

Download `open-limiter-<version>-windows-setup.exe` from the
[latest release](https://github.com/hamelatoire-plugins/open-limiter/releases/latest) and run
it. It asks for administrator rights, then has a checkbox for each format: VST3 goes to
`C:\Program Files\Common Files\VST3` and CLAP to `C:\Program Files\Common Files\CLAP`. Run it
again to update. The installer isn't signed, so SmartScreen may warn about it. Choose
"More info", then "Run anyway".

To build the installer yourself, install [Inno Setup](https://jrsoftware.org/isinfo.php) 6,
bundle the plugin, then run `installer/windows/build.ps1`:

```powershell
cargo xtask bundle limiter --release
./installer/windows/build.ps1
```

It writes the installer to `target/installer/`.

### Installing on macOS with the installer

Download `open-limiter-<version>-macos.pkg` from the
[latest release](https://github.com/hamelatoire-plugins/open-limiter/releases/latest) and open it.
Choose **Customize** to untick formats. The plugin (universal: Apple Silicon and Intel) goes to
`/Library/Audio/Plug-Ins/VST3`, `.../CLAP` and `.../Components` (the Audio Unit),
so the installer asks for an administrator password. Open a newer one to update.

The package isn't signed or notarized yet, so macOS refuses to open it at first:

- **macOS 15 Sequoia and later:** click **Done**, open **System Settings → Privacy & Security**,
  scroll down to the message about the package and click **Open Anyway**, then confirm with your
  password.
- **macOS 14 and earlier:** Control-click (or right-click) the package in Finder, choose
  **Open**, then **Open** again in the dialog.

Plugins installed by the package aren't quarantined, so they load without the `xattr` step the
zip needs. If you copied the plugin to `~/Library/Audio/Plug-Ins` before, delete that copy so
your host doesn't list it twice. macOS has no uninstaller for packages: to remove the plugin,
delete its bundles from the folders above, then forget its receipts:

```sh
pkgutil --pkgs | grep com.hamelatoire.open-limiter
sudo pkgutil --forget com.hamelatoire.open-limiter.vst3   # and .clap, .au
```

To build the package yourself on a Mac, bundle the plugin and the Audio Unit as above, then run
`./installer/macos/build.sh`. It writes the package to `target/installer/`. See
[ADR 0013](docs/adr/0013-macos-installer-with-pkgbuild.md).

### Installing on Linux with a package

Each release has a package for each distribution family, from the
[latest release](https://github.com/hamelatoire-plugins/open-limiter/releases/latest):

- Debian and Ubuntu: `open-limiter-<version>-linux-amd64.deb`, with `sudo apt install ./<file>`
- Fedora: `open-limiter-<version>-linux-x86_64.rpm`, with `sudo dnf install ./<file>`
- Arch: `open-limiter-<version>-linux-x86_64.pkg.tar.zst`, with `sudo pacman -U ./<file>`

The plugins go to `/usr/lib/vst3/OpenLimiter.vst3` and `/usr/lib/clap/OpenLimiter.clap`, where hosts
look by default. Installing needs root. Remove the plugin with the same package manager:
`sudo apt remove open-limiter`, `sudo dnf remove open-limiter` or `sudo pacman -R open-limiter`.

Without root, copy the bundles into `~/.vst3` and `~/.clap` from the zip instead. Then your host
may list the plugin twice if the package is installed too.

To build the packages yourself, bundle the plugin, then run `./installer/linux/build.sh`. It
builds whichever of `dpkg-deb`, `rpmbuild` and `makepkg` is installed, and writes to
`target/installer/`. Run `makepkg` as a normal user. See
[ADR 0015](docs/adr/0015-linux-packages.md).

## Tests

```sh
cargo test --lib
```

The tests run loud sines, an inter-sample sine, noise bursts, clicks, square edges, fast level
jumps and one-sided material through every combination of ceiling, lookahead, release mode,
link and detection mode. They check that the sample peak never passes the ceiling, that the
true peak never does in true-peak mode, that the reported latency is exactly when an impulse
comes out, that quiet material passes unchanged, that the gain recovers, that linking works,
that processing never allocates, and that the loudness meter reads the EBU test signals right.

## Releases

To publish a [release](https://github.com/hamelatoire-plugins/open-limiter/releases), add a
label to the pull request before merging it:

| Label           | Example         |
| --------------- | --------------- |
| `release:patch` | 0.1.4 → 0.1.5   |
| `release:minor` | 0.1.4 → 0.2.0   |
| `release:major` | 0.1.4 → 1.0.0   |

A merge without one of these labels publishes nothing. The release has the VST3 and CLAP
bundles for Windows, Linux and macOS attached, the Audio Unit in the macOS zip, the Windows and macOS
installers, and the Linux packages (.deb, .rpm and Arch). To publish a specific version, push a tag such as `v0.2.0`. See
[ADR 0009](docs/adr/0009-release-label-on-the-pull-request.md).

After a release, run `/update-website` in Claude Code. The skill in
`.claude/skills/update-website/` compares the site in `site/` with what the release contains,
then opens a pull request for whatever is out of date.

## Licence

GPL-3.0-or-later; see `COPYING`.
