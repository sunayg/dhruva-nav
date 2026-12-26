#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Check that a built APK asks for no storage access (issue #81).
#
#   scripts/check_apk_storage.sh <app.apk>
#
# Android reads charts only from Dhruva's own Charts folder. The source
# manifest is checked by app/test/android_manifest_test.dart; this reads
# the merged manifest in the APK, so a plugin or library that adds a
# storage permission is caught too. Fails, with a plain message, if the
# APK asks for READ/WRITE/MANAGE_EXTERNAL_STORAGE, any READ_MEDIA_*
# permission, or requestLegacyExternalStorage.
# Needs aapt2 (from $ANDROID_HOME/build-tools, or $AAPT2, or the PATH).
set -euo pipefail

if [ $# -ne 1 ]; then
  sed -n '6p' "$0" >&2
  exit 2
fi
apk=$1

fail() {
  echo "::error::$*" >&2
  exit 1
}

aapt2=${AAPT2:-}
if [ -z "$aapt2" ] && [ -n "${ANDROID_HOME:-}" ]; then
  aapt2=$(ls "$ANDROID_HOME"/build-tools/*/aapt2 2>/dev/null | sort -V | tail -1 || true)
fi
aapt2=${aapt2:-aapt2}

perms=$("$aapt2" dump permissions "$apk") || fail "Cannot read the permissions of $apk."
tree=$("$aapt2" dump xmltree --file AndroidManifest.xml "$apk") ||
  fail "Cannot read the manifest of $apk."

bad=$(grep -oE 'android\.permission\.(READ_EXTERNAL_STORAGE|WRITE_EXTERNAL_STORAGE|MANAGE_EXTERNAL_STORAGE|READ_MEDIA_[A-Z_]+)' <<<"$perms" | sort -u | tr '\n' ' ' || true)
if [ -n "$bad" ]; then
  fail "The APK asks for storage access: ${bad% }. A plugin or library may have added it; remove it with tools:node=\"remove\" in the app's manifest."
fi
if grep -q 'requestLegacyExternalStorage' <<<"$tree"; then
  fail "The APK sets requestLegacyExternalStorage."
fi
echo "No storage access asked for in $apk."
