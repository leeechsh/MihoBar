#!/usr/bin/env bash
# Runs the tests in a fresh data directory (MIHOBAR_HOME), with the panel
# shown. The tests start their own core on the fixture profile's controller,
# 127.0.0.1:9097 (MihoBar's default is 9090), and mixed port 7897: when
# another core already holds them, the tests would drive it instead, so
# this refuses.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
for port in 9097 7897; do
  # A connection, not lsof: a core the helper runs as root is invisible
  # to an unprivileged lsof.
  if nc -z -G 1 127.0.0.1 "$port" >/dev/null 2>&1; then
    echo "port $port is in use (a running MihoBar?): quit it before running the tests" >&2
    exit 1
  fi
done
# The runtime config builder the app runs the core's config through
# (src/runtime.rs finds this build).
cargo build --release --quiet --manifest-path runtime/Cargo.toml
# MihoBar ships no profile: the app's tests start from one of their own
# and an override.yaml (tests/fixtures); the first-launch tests
# (Fresh.test.tsx) from none.
with_profile() {
  local home; home="$(mktemp -d)"
  mkdir -p "$home/config"
  cp tests/fixtures/Mihobar.yaml "$home/config/"
  cp tests/fixtures/override.yaml "$home/"
  MIHOBAR_HOME="$home" MIHOBAR_SHOW_PANEL=1 nsh test "$@"
}
if [ "$#" -gt 0 ]; then
  with_profile "$@"
  exit
fi
with_profile App.test.tsx
# A broken override.yaml in a home of its own.
broken="$(mktemp -d)"
mkdir -p "$broken/config"
cp tests/fixtures/Mihobar.yaml "$broken/config/"
cp tests/fixtures/broken-override.yaml "$broken/override.yaml"
MIHOBAR_HOME="$broken" MIHOBAR_SHOW_PANEL=1 nsh test Override.test.tsx
MIHOBAR_HOME="$(mktemp -d)" MIHOBAR_SHOW_PANEL=1 nsh test Fresh.test.tsx
