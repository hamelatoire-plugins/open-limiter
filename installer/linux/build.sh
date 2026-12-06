#!/usr/bin/env bash
# Builds the Linux packages from the bundles in target/bundled, so run
# `cargo xtask bundle limiter --release` first. Writes into target/installer (ADR 0015):
#
#   open-limiter-<version>-linux-amd64.deb          Debian and Ubuntu (dpkg-deb)
#   open-limiter-<version>-linux-x86_64.rpm         Fedora (rpmbuild)
#   open-limiter-<version>-linux-x86_64.pkg.tar.zst Arch (makepkg)
#
#   ./installer/linux/build.sh                          # every format whose tool is installed
#   ./installer/linux/build.sh --format deb             # one format; fails if its tool is missing
#   ./installer/linux/build.sh --version 0.2.0          # stamp a version, as CI does
#
# The packages install the plugins system-wide: /usr/lib/vst3 and /usr/lib/clap.
# makepkg refuses to run as root, so the Arch package needs a normal user.
set -euo pipefail

repo=open-limiter
formats=all
version=

while [[ $# -gt 0 ]]; do
    case $1 in
        --version) version=$2; shift 2 ;;
        --format) formats=$2; shift 2 ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
done

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
if [[ -z $version ]]; then
    version=$(sed -n '/^\[package\]/,/^\[/s/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$root/Cargo.toml" | head -n 1)
fi
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Not a version: $version" >&2; exit 2; }

# The bundle names, as `cargo xtask bundle` names them: OpenLimiter.vst3 and OpenLimiter.clap.
name=$(sed -n 's/^[[:space:]]*name[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$root/bundler.toml" | head -n 1)
[[ -n $name ]] || { echo 'No name in bundler.toml' >&2; exit 1; }

target=${CARGO_TARGET_DIR:-$root/target}
bundled=$target/bundled
build=$target/linux
stage=$build/root
out=$target/installer

[[ -d $bundled/$name.vst3 ]] || { echo "$bundled/$name.vst3 is missing. Run: cargo xtask bundle limiter --release" >&2; exit 1; }
[[ -f $bundled/$name.clap ]] || { echo "$bundled/$name.clap is missing. Run: cargo xtask bundle limiter --release" >&2; exit 1; }

rm -rf "$build"
mkdir -p "$stage/usr/lib/vst3" "$stage/usr/lib/clap" "$stage/usr/share/licenses/$repo" "$out"

# The payload every format installs. Copied with its modes, since the plugin files must stay executable.
cp -a "$bundled/$name.vst3" "$stage/usr/lib/vst3/$name.vst3"
cp -a "$bundled/$name.clap" "$stage/usr/lib/clap/$name.clap"
cp "$root/COPYING" "$stage/usr/share/licenses/$repo/COPYING"

# Runtime libraries the editor links against, by each distribution's package name (ADR 0015).
deb_depends='libasound2, libgl1, libx11-xcb1, libxcb1, libxkbcommon0, libxcursor1'
rpm_requires='alsa-lib, mesa-libGL, libX11-xcb, libxcb, libxkbcommon, libXcursor'
arch_depends="'alsa-lib' 'libglvnd' 'libxcb' 'libxkbcommon' 'libxcursor' 'libx11'"

homepage=https://github.com/hamelatoire-plugins/open-limiter
summary='A brickwall limiter with lookahead and true-peak detection (VST3 and CLAP)'
description='A brickwall limiter for mixes and masters: lookahead, true-peak detection and an output that never passes the ceiling.'

build_deb() {
    command -v dpkg-deb >/dev/null || { echo "dpkg-deb not found: the .deb is built on Debian or Ubuntu." >&2; return 1; }
    local pkg=$build/deb/$repo
    local installed_size
    installed_size=$(du -sk "$stage" | cut -f1)
    mkdir -p "$pkg/DEBIAN"
    cp -a "$stage/usr" "$pkg/"
    cat > "$pkg/DEBIAN/control" <<EOF
Package: $repo
Version: $version
Architecture: amd64
Maintainer: hamelatoire <9772365+Hamelatoire@users.noreply.github.com>
Installed-Size: $installed_size
Depends: $deb_depends
Section: sound
Priority: optional
Homepage: $homepage
Description: $summary
 $description
EOF
    dpkg-deb --root-owner-group --build "$pkg" "$out/$repo-$version-linux-amd64.deb" >/dev/null
    echo "$out/$repo-$version-linux-amd64.deb"
}

build_rpm() {
    command -v rpmbuild >/dev/null || { echo "rpmbuild not found: the .rpm is built on Fedora (dnf install rpm-build)." >&2; return 1; }
    local top=$build/rpm
    mkdir -p "$top"/{BUILD,RPMS,SRPMS,BUILDROOT,SPECS}
    cat > "$top/SPECS/$repo.spec" <<EOF
Name: $repo
Version: $version
Release: 1%{?dist}
Summary: $summary
License: GPL-3.0-or-later
URL: $homepage
BuildArch: x86_64
Requires: $rpm_requires

%global debug_package %{nil}

%description
$description

%install
mkdir -p %{buildroot}
cp -a $stage/usr %{buildroot}/

%files
/usr/lib/vst3/$name.vst3
/usr/lib/clap/$name.clap
%license /usr/share/licenses/$repo/COPYING
EOF
    rpmbuild -bb --quiet --define "_topdir $top" "$top/SPECS/$repo.spec"
    local rpm
    rpm=$(ls "$top"/RPMS/x86_64/$repo-$version-1*.x86_64.rpm)
    cp "$rpm" "$out/$repo-$version-linux-x86_64.rpm"
    echo "$out/$repo-$version-linux-x86_64.rpm"
}

build_arch() {
    command -v makepkg >/dev/null || { echo "makepkg not found: the Arch package is built on Arch Linux." >&2; return 1; }
    [[ $(id -u) -ne 0 ]] || { echo "makepkg refuses to run as root: run this as a normal user." >&2; return 1; }
    local dir=$build/arch
    mkdir -p "$dir"
    # The PKGBUILD takes the staged payload from its own folder's parent, so it needs no source files.
    cat > "$dir/PKGBUILD" <<EOF
pkgname=$repo
pkgver=$version
pkgrel=1
pkgdesc='$summary'
arch=('x86_64')
url='$homepage'
license=('GPL-3.0-or-later')
depends=($arch_depends)
options=('!debug')
source=()

package() {
    cp -a "\$startdir/../root/usr" "\$pkgdir/"
}
EOF
    (cd "$dir" && makepkg --force --nodeps --noconfirm >/dev/null)
    local pkg
    pkg=$(ls "$dir"/$repo-$version-1-x86_64.pkg.tar.zst)
    cp "$pkg" "$out/$repo-$version-linux-x86_64.pkg.tar.zst"
    echo "$out/$repo-$version-linux-x86_64.pkg.tar.zst"
}

wanted() { [[ $formats == all || ",$formats," == *",$1,"* ]]; }

built=()
if wanted deb; then
    if [[ $formats == all ]]; then
        command -v dpkg-deb >/dev/null && built+=("$(build_deb)") || echo "Skipping .deb: dpkg-deb not found." >&2
    else
        built+=("$(build_deb)")
    fi
fi
if wanted rpm; then
    if [[ $formats == all ]]; then
        command -v rpmbuild >/dev/null && built+=("$(build_rpm)") || echo "Skipping .rpm: rpmbuild not found." >&2
    else
        built+=("$(build_rpm)")
    fi
fi
if wanted arch; then
    if [[ $formats == all ]]; then
        command -v makepkg >/dev/null && built+=("$(build_arch)") || echo "Skipping Arch package: makepkg not found." >&2
    else
        built+=("$(build_arch)")
    fi
fi

[[ ${#built[@]} -gt 0 ]] || { echo "No package was built." >&2; exit 1; }
printf 'Built %s\n' "${built[@]}"
