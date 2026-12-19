---
status: accepted
---

# Linux installers are .deb, .rpm and Arch packages that install system-wide

Linux users got zipped bundles and had to copy them into `~/.vst3` and `~/.clap` by hand. CI now also builds one package per distribution family from the same bundles: `open-limiter-<version>-linux-amd64.deb` for Debian and Ubuntu, `open-limiter-<version>-linux-x86_64.rpm` for Fedora, and `open-limiter-<version>-linux-x86_64.pkg.tar.zst` for Arch. They join the zips and the Windows and macOS installers on each release. The packages are built by `installer/linux/build.sh`.

## Where the files go

The packages install to the system-wide folders that hosts scan by default:

- `/usr/lib/vst3/OpenLimiter.vst3`
- `/usr/lib/clap/OpenLimiter.clap`
- `/usr/share/licenses/open-limiter/COPYING`

Installing a package needs root, as every package manager does. A per-user install (`~/.vst3`, `~/.clap`) can't come from a package, so the README keeps the manual copy for people without root.

## The packages

- One payload, staged once by `build.sh` in `target/linux/root` from `target/bundled`, then wrapped three ways. The packages hold no code of their own.
- **Package names are `open-limiter` in every format.** Like the macOS identifiers ([ADR 0013](0013-macos-installer-with-pkgbuild.md)), never change them once published: the package manager uses them to upgrade and remove the plugin.
- The version comes from `Cargo.toml`, or from `--version` as CI passes it. It must be `x.y.z`, so it is valid in all three formats. Debian and RPM use `Release 1`, and Arch `pkgrel=1`.
- Runtime dependencies are the libraries the editor links against. They are listed by hand, once per format:

| Format | Dependencies |
| ------ | ------------ |
| Debian | `libasound2`, `libgl1`, `libx11-xcb1`, `libxcb1`, `libxkbcommon0`, `libxcursor1` |
| Fedora | `alsa-lib`, `mesa-libGL`, `libX11-xcb`, `libxcb`, `libxkbcommon`, `libXcursor` |
| Arch | `alsa-lib`, `libglvnd`, `libxcb`, `libxkbcommon`, `libxcursor`, `libx11` |

  JACK is not required. The standalone build can use it, but the plugins don't.
- The licence is GPL-3.0-or-later, as in `Cargo.toml`.
- The packages are not signed yet. Signed repositories (apt, COPR, AUR) are a later step.

## Building and testing

- **Debian** is built with `dpkg-deb` on `ubuntu-22.04`, the runner that builds the Linux bundles, so the library requirements stay low.
- **Fedora** is built with `rpmbuild` inside a `fedora` container.
- **Arch** is built with `makepkg` inside an `archlinux` container, as a normal user, since `makepkg` refuses to run as root.
- Each packaging job installs its package on the same runner or container, checks that the bundles are in `/usr/lib/vst3` and `/usr/lib/clap`, then removes the package and checks they are gone.
- The packaging jobs are not required checks. They gate the release, as the macOS installer does, because the Release job waits for every build job.

## ARM64

The packages are also built for ARM64 Linux, following the family rule in open-plugins-bundle's ADR 0012. `installer/linux/build.sh` takes `--arch x86_64|aarch64`, and by default reads the architecture from the `.clap`'s ELF header. The ARM64 files are `-linux-arm64.deb`, `-linux-aarch64.rpm` and `-linux-aarch64.pkg.tar.zst`, built from the `linux-arm64` bundles by the `packages-*-arm64` jobs. The package names don't change. The `.deb` and `.rpm` are built and installed on GitHub's ARM runner. The Arch package is built for `aarch64` in the x86_64 `archlinux` container, since Docker Hub has no ARM64 image, and isn't installed there.

## Considered Options

- **Per-user installs to `~/.vst3` and `~/.clap`:** no root, but a package can't do it for every user, and a tarball plus script would be a second installer to maintain. Left as a manual step in the README.
- **`/usr/local/lib`:** the convention for software installed by hand rather than by a distribution's package manager, so packages don't use it.
- **One AppImage or tarball for all distributions:** works everywhere, but the hosts can't see it without setup, and it doesn't upgrade or uninstall through the package manager.
- **Dependencies found with `dpkg-shlibdeps` or `rpm`'s automatic detection:** more exact, but it adds a dependency on the packaging tools. The hand-written list is short and changes rarely.

## Consequences

- A package has to be built on each distribution family for its library names and versions. A change to the dependency list has to be made in all three formats.
- Hosts only see the system-wide plugin once the package is installed. A user who also copied the plugin to `~/.vst3` or `~/.clap` has two copies, and hosts may list both.
- The packages can't be built on Windows or macOS, so the Linux packaging jobs only run on a Linux runner or container.
