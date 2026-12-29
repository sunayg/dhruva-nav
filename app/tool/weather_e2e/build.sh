#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds the app the weather end-to-end test drives: a release build for the
# x86_64 emulator, with the `e2e-net` feature (stand-in forecast servers, used
# only when the test puts e2e-net.json in the app's data folder). It is signed
# with the debug key. Never ship it. See docs/e2e-weather.md.
#   app/tool/weather_e2e/build.sh        prints the APK's path at the end
set -euo pipefail
APP=$(cd "$(dirname "$0")/../.." && pwd)
command -v flutter >/dev/null ||
  PATH="$(sed -n 's/^flutter.sdk=//p' "$APP/android/local.properties")/bin:$PATH"
export PATH GRADLE_OPTS="-Dorg.gradle.daemon=false"
cd "$APP"
flutter pub get >/dev/null
trap '"$APP/android/gradlew" -p "$APP/android" --stop >/dev/null 2>&1 || true' EXIT
JOBS=${JOBS:-3} dhruva-build env -C "$APP" "PATH=$PATH" \
  flutter build apk --release --target-platform android-x64 \
  --android-project-arg=e2e-net=1
APK=$APP/build/app/outputs/flutter-apk/app-release.apk
unzip -p "$APK" lib/x86_64/libdhruva_bridge.so | grep -acF e2e-net.json >/dev/null || {
  echo "The stand-in hook is not in this build." >&2
  exit 1
}
echo "$APK"
