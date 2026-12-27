#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests for check_apk_storage.sh with a fake aapt2 that prints what a
# real one would. CI runs the check itself on every APK it builds.
# Run: scripts/test_check_apk_storage.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$HOME/.cache/dhruva-scratch"
work=$(mktemp -d "$HOME/.cache/dhruva-scratch/test-check-apk.XXXXXX")
trap 'rm -rf "$work"' EXIT
fails=0

# fake_aapt2 <permissions...>: one per line, as `aapt2 dump permissions`.
# LEGACY=1 puts requestLegacyExternalStorage in the manifest tree.
fake_aapt2() {
  {
    echo '#!/usr/bin/env bash'
    echo 'case "$2" in'
    echo '  permissions)'
    echo "    echo \"package: org.dhruvanav.dhruva\""
    for p in "$@"; do
      echo "    echo \"uses-permission: name='android.permission.$p'\""
    done
    echo '    ;;'
    echo '  xmltree)'
    echo '    echo "E: manifest (line=2)"'
    echo '    echo "  E: application (line=10)"'
    if [ "${LEGACY:-0}" = 1 ]; then
      echo '    echo "    A: android:requestLegacyExternalStorage(0x01010603)=true"'
    fi
    echo '    ;;'
    echo 'esac'
  } > "$work/aapt2"
  chmod +x "$work/aapt2"
}

check() { AAPT2="$work/aapt2" "$here/check_apk_storage.sh" "$work/app.apk" 2>&1; }

passes() { # name
  local out
  if ! out=$(check); then
    echo "FAIL: $1 refused: $out"
    fails=$((fails + 1))
  fi
}

refused_with() { # name message
  local out
  if out=$(check); then
    echo "FAIL: $1 passed"
    fails=$((fails + 1))
  elif ! grep -q "$2" <<<"$out"; then
    echo "FAIL: $1: want '$2', got: $out"
    fails=$((fails + 1))
  fi
}

touch "$work/app.apk"
fake_aapt2 ACCESS_FINE_LOCATION POST_NOTIFICATIONS WAKE_LOCK
passes clean
fake_aapt2 INTERNET READ_EXTERNAL_STORAGE
refused_with read "READ_EXTERNAL_STORAGE"
fake_aapt2 WRITE_EXTERNAL_STORAGE
refused_with write "WRITE_EXTERNAL_STORAGE"
fake_aapt2 MANAGE_EXTERNAL_STORAGE
refused_with manage "MANAGE_EXTERNAL_STORAGE"
fake_aapt2 READ_MEDIA_IMAGES
refused_with media "READ_MEDIA_IMAGES"
LEGACY=1 fake_aapt2 INTERNET
refused_with legacy "requestLegacyExternalStorage"
# A broken aapt2 is a failure, not a pass.
printf '#!/usr/bin/env bash\nexit 1\n' > "$work/aapt2"
refused_with broken "Cannot read the permissions"

if [ "$fails" -ne 0 ]; then
  echo "$fails failed"
  exit 1
fi
echo "check_apk_storage.sh: all tests passed"
