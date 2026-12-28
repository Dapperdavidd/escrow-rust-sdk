#!/usr/bin/env bash
#
# Fetches compiled escrow programs from the program repo's releases.
#
# The binary is a build output of another repo, so it is not committed here:
# programs/ is gitignored and filled by this script. CI runs it before the
# LiteSVM suite; a contributor runs it once after cloning.
#
#   scripts/fetch-program.sh            # every version vendored in idl/
#   scripts/fetch-program.sh 0.1.0      # just that one
#
# For each version it downloads escrow.so and the release's checksums, verifies
# the binary against them, and checks the release's IDL against the copy
# vendored here. A mismatch on either means the snapshot in idl/ is not the
# interface the released binary actually has, which would make every
# conformance test in this repo a statement about the wrong program.

set -euo pipefail

PROGRAM_REPO="${PROGRAM_REPO:-Dapperdavidd/escrow-program}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IDL_DIR="$ROOT/idl"
OUT_DIR="$ROOT/programs"

die() { echo "error: $*" >&2; exit 1; }

command -v gh >/dev/null || die "the GitHub CLI (gh) is needed to download releases"

# sha256sum on Linux, shasum -a 256 on macOS.
if command -v sha256sum >/dev/null; then
  sha256() { sha256sum "$1" | cut -d' ' -f1; }
else
  sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

# Versions come from the vendored IDL filenames, so this script and the test
# suite can never disagree about which releases are in play.
vendored_versions() {
  for idl in "$IDL_DIR"/escrow-*.json; do
    [ -e "$idl" ] || die "no vendored IDLs in $IDL_DIR"
    basename "$idl" | sed -E 's/^escrow-(.*)\.json$/\1/'
  done
}

# `mapfile` would be tidier but is bash 4, and macOS still ships 3.2.
versions=()
if [ "$#" -gt 0 ]; then
  versions=("$@")
else
  while IFS= read -r version; do
    versions+=("$version")
  done < <(vendored_versions)
fi

mkdir -p "$OUT_DIR"

for version in "${versions[@]}"; do
  tag="v$version"
  vendored_idl="$IDL_DIR/escrow-$version.json"
  [ -f "$vendored_idl" ] || die "no vendored IDL for $version at $vendored_idl"

  echo "==> $tag"
  work="$(mktemp -d)"
  # shellcheck disable=SC2064  # $work is expanded now on purpose.
  trap "rm -rf '$work'" EXIT

  gh release download "$tag" \
    --repo "$PROGRAM_REPO" \
    --pattern 'escrow.so' \
    --pattern 'escrow.json' \
    --pattern 'checksums.txt' \
    --dir "$work" \
    || die "could not download $tag from $PROGRAM_REPO"

  published="$(awk '$2 == "escrow.so" { print $1 }' "$work/checksums.txt")"
  [ -n "$published" ] || die "$tag has no checksum for escrow.so"
  actual="$(sha256 "$work/escrow.so")"
  [ "$published" = "$actual" ] \
    || die "escrow.so from $tag hashes to $actual, but the release says $published"
  echo "    escrow.so sha256 $actual verified"

  # The IDL is the contract the conformance suite checks against, so the copy
  # here has to be byte for byte the one that shipped with this binary.
  if ! diff -q "$work/escrow.json" "$vendored_idl" >/dev/null; then
    diff -u "$vendored_idl" "$work/escrow.json" || true
    die "the IDL vendored at $vendored_idl is not the one released in $tag"
  fi
  echo "    idl matches $vendored_idl"

  install -m 644 "$work/escrow.so" "$OUT_DIR/escrow-$version.so"
  echo "    saved to programs/escrow-$version.so"

  rm -rf "$work"
  trap - EXIT
done

echo "done"
