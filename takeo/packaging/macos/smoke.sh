#!/usr/bin/env bash
# Runs the packaged programs once. Catches what a compiler cannot: a missing symbol on the oldest supported
# system, a broken signature, a crash while starting, an archive that an installed copy cannot update from.
set -euo pipefail
cd "$(dirname "$0")/../.."
APP="${RUNNER_TEMP:-/tmp}/Takeo.app"
"$APP/Contents/Helpers/takeo" doctor | tee /dev/stderr | grep "^ok .*Paisagens" > /dev/null
"$APP/Contents/MacOS/Takeo" --self-test
if [[ -n "${CI:-}" ]]; then
  # The signature is of a key of the test: the program under test puts in place what the test has checked and prepared.
  # With `--workspace` it is the test that the workflow has already compiled.
  TAKEO_PACKAGED="$(echo "$PWD"/dist/Takeo-*.app.tar.gz)" cargo test --locked --workspace --test change
fi
