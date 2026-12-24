#!/usr/bin/env bash
# Runs the packaged programs once. Catches what a compiler cannot: a missing symbol on the oldest supported
# system, a broken signature, a crash while starting.
set -euo pipefail
APP="${RUNNER_TEMP:-/tmp}/Takeo.app"
"$APP/Contents/Helpers/takeo" doctor | tee /dev/stderr | grep "^ok .*Paisagens" > /dev/null
"$APP/Contents/MacOS/Takeo" --self-test
