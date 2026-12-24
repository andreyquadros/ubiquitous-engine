#!/usr/bin/env bash
# Builds Takeo.app and a DMG into takeo/dist.
#
#   packaging/macos/bundle.sh 0.1.42
#   TAKEO_SIGN_IDENTITY="Developer ID Application: ..." packaging/macos/bundle.sh 0.1.42
#
# Without an identity the app gets an ad-hoc signature. macOS ties the screen recording permission to the
# signature, so every ad-hoc build has to be authorised again; a self-signed certificate is enough to avoid it.
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION="${1:-0.1.0}"
IDENTITY="${TAKEO_SIGN_IDENTITY:--}"
export MACOSX_DEPLOYMENT_TARGET=13.0

TAKEO_VERSION="$VERSION" cargo build --release --locked -p takeo-app -p takeo-cli
OUT="${CARGO_TARGET_DIR:-target}/release"
rm -rf dist && mkdir -p dist
APP="dist/Takeo.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/scenery"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
cp "$OUT/takeo-app" "$APP/Contents/MacOS/Takeo"
# The command-line tool cannot sit next to the app: file names are case-insensitive on macOS.
mkdir -p "$APP/Contents/Helpers"
cp "$OUT/takeo" "$APP/Contents/Helpers/takeo"
cp packaging/macos/Takeo.icns "$APP/Contents/Resources/"
cp assets/scenery/*.webp "$APP/Contents/Resources/scenery/"
cp THIRD-PARTY-NOTICES.md "$APP/Contents/Resources/"

SIGN=(codesign --force --options runtime --entitlements packaging/macos/entitlements.plist --sign "$IDENTITY")
[[ "$IDENTITY" == "-" ]] || SIGN+=(--timestamp)
"${SIGN[@]}" "$APP/Contents/Helpers/takeo"
"${SIGN[@]}" "$APP"
codesign --verify --strict --verbose=2 "$APP"

STAGE="$(mktemp -d)"
cp -R "$APP" "$STAGE/" && ln -s /Applications "$STAGE/Applications"
hdiutil create -quiet -volname Takeo -srcfolder "$STAGE" -format ULFO -ov "dist/Takeo-$VERSION-macos-arm64.dmg"
rm -rf "$STAGE"
# Artifacts lose modes and symlinks when a folder is uploaded; the DMG keeps them.
mv "$APP" "${RUNNER_TEMP:-/tmp}/Takeo.app.new" && rm -rf "${RUNNER_TEMP:-/tmp}/Takeo.app" \
  && mv "${RUNNER_TEMP:-/tmp}/Takeo.app.new" "${RUNNER_TEMP:-/tmp}/Takeo.app"
echo "dist/Takeo-$VERSION-macos-arm64.dmg"
