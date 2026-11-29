"""Stamps a release version into the crates before CI builds them.

    python .github/set_version.py 0.1.3

The plugins report CARGO_PKG_VERSION to the host, so this keeps them in step with the release.
Manifests that don't exist yet are skipped.
"""

import re
import sys
from pathlib import Path

version = sys.argv[1]
if not re.fullmatch(r"\d+\.\d+\.\d+", version):
    sys.exit(f"Not a version: {version}")

root = Path(__file__).resolve().parent.parent

for manifest in ["Cargo.toml"]:
    path = root / manifest
    if not path.exists():
        continue
    text = path.read_text(encoding="utf-8")
    # Only the package's own version: the first `version =` line under [package].
    text = re.sub(r'(\[package\][^\[]*?\nversion = )"[^"]*"', rf'\g<1>"{version}"', text, count=1)
    path.write_text(text, encoding="utf-8")


print(f"Version set to {version}")
