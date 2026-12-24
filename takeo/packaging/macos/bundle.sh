#!/usr/bin/env bash
# Builds Takeo.app into takeo/dist: a DMG for the first time, and the archive that installed copies update from.
#
#   packaging/macos/bundle.sh 0.1.42
#   TAKEO_SIGN_IDENTITY="Developer ID Application: ..." packaging/macos/bundle.sh 0.1.42
#
# Without a version it is a build for this computer, which never looks for another one.
#
# The permissions to record belong to a requirement that macOS reads in the signature of the program ("designated
# requirement") and that the next version has to satisfy too. With an identity of Apple, it is that identity. An
# ad-hoc signature has none, and its requirement is the hash of the build: each update would lose the permissions.
# So we write another one, which is only the name of the app.
#
# The price: any program signed ad hoc under this name satisfies it as well. Something malicious that already runs
# on that Mac could record the screen, the camera and the microphone without a question. Only a Developer ID
# closes this door. The permissions are then asked for once more, and nothing else changes.
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION="${1:-0.1.0}"
IDENTITY="${TAKEO_SIGN_IDENTITY:--}"
NAME="app.ubiqx.takeo"
export MACOSX_DEPLOYMENT_TARGET=13.0

export TAKEO_VERSION="${1:-}"
TAKEO_COMMIT="$(git rev-parse --short=7 HEAD)" TAKEO_DATE="$(git log -1 --format=%cs)" \
  cargo build --release --locked -p takeo-app -p takeo-cli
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
[[ "$IDENTITY" != "-" ]] || SIGN+=(--requirements "=designated => identifier \"$NAME\"")
"${SIGN[@]}" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
REQUIREMENT="$(codesign -d -r- "$APP" 2>/dev/null)"
echo "$REQUIREMENT"
if [[ "$REQUIREMENT" != *"designated => "*"identifier \"$NAME\""* || "$REQUIREMENT" == *cdhash* ]]; then
  echo "the next version would lose the permissions to record" >&2
  exit 1
fi

# Without the variable, tar adds files of its own for the extended attributes, and the signature does not know them.
COPYFILE_DISABLE=1 tar -czf "dist/Takeo-$VERSION-macos-arm64.app.tar.gz" -C dist Takeo.app
STAGE="$(mktemp -d)"
cp -R "$APP" "$STAGE/" && ln -s /Applications "$STAGE/Applications"
# hdiutil fills the image by mounting it, and XProtect looks at what is mounted. When it is still looking at the end,
# the image is not let go ("Resource busy"). That passes, so there is another try, and the log says why.
for wait in 2 5 10 20 0; do
  hdiutil create -volname Takeo -srcfolder "$STAGE" -format ULFO -ov "dist/Takeo-$VERSION-macos-arm64.dmg" && break
  ((wait)) || exit 1
  sleep "$wait"
done
rm -rf "$STAGE"
# Artifacts lose modes and symlinks when a folder is uploaded; the DMG keeps them.
mv "$APP" "${RUNNER_TEMP:-/tmp}/Takeo.app.new" && rm -rf "${RUNNER_TEMP:-/tmp}/Takeo.app" \
  && mv "${RUNNER_TEMP:-/tmp}/Takeo.app.new" "${RUNNER_TEMP:-/tmp}/Takeo.app"
ls -l dist
