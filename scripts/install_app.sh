#!/bin/bash
# Explicitly install the regular build for this account. No automatic launch.
set -euo pipefail
if [[ $# != 1 || ( "$1" != --install && "$1" != --replace ) ]]; then
  echo 'Usage: bash scripts/install_app.sh --install  (first install) or --replace  (update)' >&2
  exit 64
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
SOURCE="$ROOT/build/Tactpair.app"
DEST="$HOME/Applications/Tactpair.app"
check_bundle() {
  local app="$1" plist="$1/Contents/Info.plist"
  [[ -d "$app" && ! -L "$app" && -f "$plist" && -x "$app/Contents/MacOS/Tactpair" ]] &&
    [[ "$(/usr/bin/plutil -extract CFBundleIdentifier raw "$plist")" == org.tactpair.studio ]] &&
    [[ "$(/usr/bin/plutil -extract CFBundleExecutable raw "$plist")" == Tactpair ]] &&
    /usr/bin/codesign --verify --deep --strict "$app"
}
if ! check_bundle "$SOURCE"; then
  echo 'Build the regular Tactpair bundle first.' >&2
  exit 1
fi
if [[ "$1" == --install && ( -e "$DEST" || -L "$DEST" ) ]]; then
  echo 'The destination exists. Use --replace to update an existing Tactpair installation.' >&2
  exit 1
elif [[ "$1" == --replace ]] && ! check_bundle "$DEST"; then
  echo 'The destination is not a valid Tactpair installation.' >&2
  exit 1
fi
mkdir -p "$HOME/Applications"
STAGE="$(mktemp -d "$HOME/Applications/.tactpair.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
/usr/bin/ditto "$SOURCE" "$STAGE/Tactpair.app"
check_bundle "$STAGE/Tactpair.app"
if /usr/bin/pgrep -x Tactpair >/dev/null; then
  echo 'Quit Tactpair before installing.' >&2
  exit 1
fi
# Atomic same-volume install. An unexpected existing target fails first install.
# A failed swap leaves the previous bundle in place.
/usr/bin/python3 - "$1" "$STAGE/Tactpair.app" "$DEST" <<'PY'
import ctypes
import os
import sys

rename = ctypes.CDLL(None, use_errno=True).renamex_np
rename.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
rename.restype = ctypes.c_int
RENAME_SWAP, RENAME_EXCL = 2, 4
flags = RENAME_SWAP if sys.argv[1] == "--replace" else RENAME_EXCL
if rename(os.fsencode(sys.argv[2]), os.fsencode(sys.argv[3]), flags):
    err = ctypes.get_errno()
    raise OSError(err, os.strerror(err))
PY
check_bundle "$DEST"
printf 'Installed %s\n' "$DEST"
