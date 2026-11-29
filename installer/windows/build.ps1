# Builds the Windows installer from the bundles in target/bundled, so run
# `cargo xtask bundle limiter --release` first.
# Writes target/installer/open-limiter-<version>-windows-setup.exe.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."

# The bundle name, as `cargo xtask bundle` names the files.
$bundler = Get-Content "$root\bundler.toml" -Raw
if ($bundler -notmatch '(?m)^\s*name\s*=\s*"([^"]+)"') { throw 'No name in bundler.toml' }
$name = $Matches[1]

# The plugin crate's version, and the target directory (which CARGO_TARGET_DIR can move).
$metadata = cargo metadata --manifest-path "$root\Cargo.toml" --format-version 1 --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$version = ($metadata.packages | Where-Object name -eq 'limiter').version
$target = $metadata.target_directory
$bundled = "$target\bundled"

foreach ($bundle in "$name.vst3", "$name.clap") {
    if (-not (Test-Path "$bundled\$bundle")) {
        throw "$bundled\$bundle is missing. Run: cargo xtask bundle limiter --release"
    }
}

# iscc is on PATH after `choco install innosetup`. A winget or manual install leaves it in
# Inno Setup's own folder.
$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    $iscc = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $iscc) { throw 'Inno Setup not found. Install it with: choco install innosetup' }

Write-Host "Building the installer for $name $version"
& $iscc "/DBundleName=$name" "/DAppVersion=$version" "/DBundleDir=$bundled" `
    "/O$target\installer" "$PSScriptRoot\limiter.iss"
if ($LASTEXITCODE -ne 0) { throw "iscc failed with exit code $LASTEXITCODE" }
