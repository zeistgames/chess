#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copies the Zeist chess crate (the rules and Zeist's computer, in Rust) one way from a Zeist checkout into core/crate
# and records the revision. The crate is written in Zeist's repository; changes are made there and copied here,
# never the other way. Then run core/build-wasm.sh.
#
#   core/sync-crate.sh [revision]      (default: the last change to engine/chess on the checkout's current branch)
#
# The checkout defaults to ../zeist beside this repository (ZEIST_REPO overrides it).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="${ZEIST_REPO:-$HERE/../../zeist}"
REV="$(git -C "$REPO" rev-parse "${1:-$(git -C "$REPO" log -1 --format=%H -- engine/chess)}")"
rm -rf "$HERE/crate"
mkdir -p "$HERE/crate"
git -C "$REPO" archive "$REV" engine/chess | tar -x -C "$HERE/crate" --strip-components 2
{
  echo "The Zeist chess crate (the rules of chess and Zeist's computer), copied from Zeist's repository by core/sync-crate.sh."
  echo "Revision: $REV"
  echo "Author: Amrith. License: AGPL-3.0-or-later (see LICENSE at the root of this repository)."
} > "$HERE/crate/SOURCE"
echo "Copied engine/chess at $REV."
