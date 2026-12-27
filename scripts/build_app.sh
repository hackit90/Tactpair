#!/bin/bash
# Builds a standalone macOS bundle. Never installs or runs the app.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "$ROOT"

NAME="Tactpair"
EXECUTABLE="Tactpair"
IDENTIFIER="org.tactpair.studio"
ARGS=(--release --locked --bin mac-peripheral-studio)
if [[ $# == 1 && "$1" == --preview ]]; then
  NAME="Tactpair Preview"
  EXECUTABLE="TactpairPreview"
  IDENTIFIER="org.tactpair.studio.preview"
  ARGS+=(--features preview-only)
elif [[ $# == 1 && "$1" == --device-preview ]]; then
  NAME="Tactpair Device Preview"
  EXECUTABLE="TactpairDevicePreview"
  IDENTIFIER="org.tactpair.studio.device-preview"
  ARGS+=(--features device-preview)
elif [[ $# != 0 ]]; then
  echo 'Usage: bash scripts/build_app.sh [--preview | --device-preview]' >&2
  exit 64
fi

if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo 'Build Tactpair in a native Apple Silicon macOS shell.' >&2
  exit 1
fi
RUSTUP="${RUSTUP:-rustup}"
TOOLCHAIN="$(awk -F '"' '/^channel = / {print $2}' rust-toolchain.toml)"
if ! RUSTC="$("$RUSTUP" which --toolchain "$TOOLCHAIN" rustc)"; then
  echo "Install the pinned toolchain with rustup toolchain install $TOOLCHAIN --profile minimal --component clippy,rustfmt" >&2
  exit 1
fi
export PATH="$(dirname "$RUSTC"):$PATH"
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
# Cargo splits ordinary RUSTFLAGS at spaces, including spaces inside paths.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home/build"$'\x1f'"--remap-path-prefix=$ROOT=/workspace/tactpair"
"$RUSTUP" run "$TOOLCHAIN" cargo build "${ARGS[@]}"

mkdir -p build
STAGE="$(mktemp -d "$ROOT/build/.bundle.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/$NAME.app"
BIN="$APP/Contents/MacOS/$EXECUTABLE"
PLIST="$APP/Contents/Info.plist"
RES="$APP/Contents/Resources"
mkdir -p "$APP/Contents/MacOS" "$RES"
/usr/bin/install -m 755 "$CARGO_TARGET_DIR/release/mac-peripheral-studio" "$BIN"
/usr/bin/strip -S "$BIN"
/usr/bin/python3 scripts/check_public.py --binary "$BIN"
cp Resources/Info.plist "$PLIST"
cp LICENSE Resources/{PrivacyInfo.xcprivacy,THIRD_PARTY.txt,LICENSE-LUCIDE,AppIcon.icns} "$RES/"
/usr/bin/plutil -replace CFBundleExecutable -string "$EXECUTABLE" "$PLIST"
/usr/bin/plutil -replace CFBundleIdentifier -string "$IDENTIFIER" "$PLIST"
for key in CFBundleDisplayName CFBundleName; do
  /usr/bin/plutil -replace "$key" -string "$NAME" "$PLIST"
done
SIGN="${CODE_SIGN_IDENTITY:--}"
if [[ "$SIGN" == "-" ]]; then
  /usr/bin/plutil -replace MPSDistributionChannel -string Local "$PLIST"
fi
/usr/bin/plutil -lint "$PLIST" "$RES/PrivacyInfo.xcprivacy"
/usr/bin/codesign --force --options runtime --timestamp=none --sign "$SIGN" "$APP"
/usr/bin/codesign --verify --deep --strict "$APP"

# Only replace a previous build of the exact same product and channel.
DEST="$ROOT/build/$NAME.app"
if [[ -L "$DEST" ]]; then
  echo 'Refusing to replace a symlink in build/.' >&2
  exit 1
elif [[ -e "$DEST" ]]; then
  [[ "$(/usr/bin/plutil -extract CFBundleIdentifier raw "$DEST/Contents/Info.plist")" == "$IDENTIFIER" ]] || exit 1
  mv "$DEST" "$STAGE/previous.app"
fi
mv "$APP" "$DEST"
printf 'Built and verified %s\n' "$DEST"
