#!/usr/bin/env bash
# Builds the release executable with one job, which a small machine has enough memory for.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO_PROFILE_RELEASE_DEBUG=0 cargo build --release -j 1 --manifest-path "$root/Cargo.toml" 2>&1 |
  grep -E '^(warning|error)|Finished' -A6 | tail -40
exit "${PIPESTATUS[0]}"
