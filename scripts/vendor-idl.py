#!/usr/bin/env python3
"""Vendors a new program release into this repo.

Two things have to move together when the program publishes a release: the
IDL snapshot in `idl/`, which every conformance test reads, and
`SUPPORTED_PROGRAM_VERSIONS` in the SDK, which is the list this repo claims to
have been tested against. A test asserts the two agree, so doing one without
the other fails the suite — which is the point, but it is nicer to do both at
once.

Usage:
    vendor-idl.py --idl <downloaded escrow.json> [--version 0.2.0]

The version is read from the IDL's own metadata unless given.
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAM_RS = ROOT / "crates" / "sdk" / "src" / "program.rs"
VERSIONS_PATTERN = re.compile(
    r"(pub const SUPPORTED_PROGRAM_VERSIONS: &\[&str\] = &\[)(.*?)(\];)",
    re.DOTALL,
)


def sort_key(version: str) -> tuple:
    """Orders versions the way a person would, so 0.10.0 follows 0.9.0.

    Anything that is not three numbers sorts last, which is where a tag like
    `0.2.0-rc1` belongs relative to the release it precedes becoming final.
    """
    parts = version.split("-", 1)
    numbers = parts[0].split(".")
    try:
        return (0, tuple(int(part) for part in numbers), parts[1] if len(parts) > 1 else "")
    except ValueError:
        return (1, (), version)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--idl", required=True, type=Path, help="the release's escrow.json")
    parser.add_argument("--version", help="defaults to the IDL's metadata.version")
    args = parser.parse_args()

    idl = json.loads(args.idl.read_text())
    version = args.version or idl.get("metadata", {}).get("version")
    if not version:
        sys.exit("error: the IDL has no metadata.version and none was given")

    stated = idl.get("metadata", {}).get("version")
    if stated != version:
        sys.exit(f"error: asked to vendor {version} but the IDL says {stated}")

    destination = ROOT / "idl" / f"escrow-{version}.json"
    if args.idl.resolve() == destination.resolve():
        # Re-running against the copy already in idl/ is a no-op rather than an
        # error, so the script is safe to run twice.
        print(f"{destination.relative_to(ROOT)} is already vendored")
    else:
        shutil.copyfile(args.idl, destination)
        print(f"vendored {destination.relative_to(ROOT)}")

    versions = sorted(
        {path.name[len("escrow-") : -len(".json")] for path in (ROOT / "idl").glob("escrow-*.json")},
        key=sort_key,
    )

    source = PROGRAM_RS.read_text()
    match = VERSIONS_PATTERN.search(source)
    if not match:
        sys.exit(f"error: could not find SUPPORTED_PROGRAM_VERSIONS in {PROGRAM_RS}")

    listed = ", ".join(f'"{version}"' for version in versions)
    updated = source[: match.start(2)] + listed + source[match.end(2) :]
    PROGRAM_RS.write_text(updated)
    print(f"SUPPORTED_PROGRAM_VERSIONS is now [{listed}]")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
