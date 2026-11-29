#!/usr/bin/env bash
# Builds target/bundled/<name>.component, a universal Audio Unit, from the universal CLAP.
# Run `cargo xtask bundle-universal limiter --release` first. macOS only.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)

name=$(sed -nE 's/^name = "(.*)"/\1/p' "$root/bundler.toml" | head -n 1)
version=$(sed -nE '/^\[package\]/,/^\[/ s/^version = "(.*)"/\1/p' "$root/Cargo.toml" | head -n 1)
clap="$root/target/bundled/$name.clap"
if [[ ! -d "$clap" ]]; then
  echo "$clap is missing. Run: cargo xtask bundle-universal limiter --release" >&2
  exit 1
fi

build="$root/target/au"
cmake -S "$root/au" -B "$build" -G "Unix Makefiles" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_OSX_ARCHITECTURES="arm64;x86_64" \
  -DCMAKE_OSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-10.13}" \
  -DPLUGIN_CLAP="$clap" -DPLUGIN_NAME="$name" -DPLUGIN_VERSION="$version"
cmake --build "$build" --config Release --target limiter_auv2 -j "$(sysctl -n hw.ncpu)"

component=$(find "$build" -name "$name.component" -type d -prune | head -n 1)
rm -rf "$root/target/bundled/$name.component"
cp -R "$component" "$root/target/bundled/"
codesign --force --deep --sign - "$root/target/bundled/$name.component"
echo "Built target/bundled/$name.component ($version)"
