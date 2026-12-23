#!/usr/bin/env python3
"""Prints the version of rlogg.

usage: scripts/version.py [TAG]

Fails if the version is not made of three numbers, which Windows needs, or if
TAG is not that version with a leading "v".
"""

import re
import sys
import tomllib
from pathlib import Path

manifest = Path(__file__).resolve().parent.parent / "Cargo.toml"
version = tomllib.loads(manifest.read_text())["workspace"]["package"]["version"]
if not re.fullmatch(r"\d+\.\d+\.\d+", version):
    sys.exit(f"The version {version} in Cargo.toml is not made of three numbers")
if sys.argv[1:] not in ([], [f"v{version}"]):
    sys.exit(f"{' '.join(sys.argv[1:])} does not match the version {version} in Cargo.toml")
print(version)
