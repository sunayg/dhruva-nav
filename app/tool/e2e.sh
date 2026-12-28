#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Runs one end-to-end test of the real app on a local Android emulator
# (issue #109). Manual only: nothing runs this automatically (no CI, no
# schedule, no hooks). See docs/e2e-tests.md.
#
#   app/tool/e2e.sh <test>     run one test, e.g. land-at-zoom
#   app/tool/e2e.sh --list     list the tests
#
# What a run does:
# 1. Builds the x86_64 debug app with the test as its entry point, and the
#    instrumentation APK, through dhruva-build (memory-capped), with a
#    small Gradle heap and no Gradle or Kotlin daemon left behind. The
#    build stays cached in app/build and target/, so a second run is quick.
# 2. Makes the emulator AVD "dhruva-e2e" if it is missing (installs the
#    emulator and system image with sdkmanager the first time), then
#    boots it headless.
# 3. Serves the test chart pack on a free local port and forwards it into
#    the emulator as 127.0.0.1:8765: the tests never use the real chart servers.
# 4. Installs the app fresh with every runtime permission granted (a
#    permission dialog would pause the app), runs the test, and keeps the
#    output, logcat and screenshots in ~/.cache/dhruva-scratch/e2e/runs/.
# 5. Shuts the emulator down and stops the test server and Gradle.
#
# One run at a time (a lock). Exit status: 0 passed; 1 failed; 3 failed,
# but the test says it waits on an open bug ("// e2e: waits on #N").

set -uo pipefail

APP=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$APP/.." && pwd)
TESTS=$APP/integration_test/e2e
WORK=$HOME/.cache/dhruva-scratch/e2e
SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}
ADB=$SDK/platform-tools/adb
EMULATOR=$SDK/emulator/emulator
SDKMANAGER=$SDK/cmdline-tools/latest/bin/sdkmanager
AVDMANAGER=$SDK/cmdline-tools/latest/bin/avdmanager
AVD=dhruva-e2e
IMAGE="system-images;android-34;google_apis;x86_64"
NDK_VERSION=28.2.13676358
PORT=8765
EMU_PORT=5580
export ANDROID_SERIAL=emulator-$EMU_PORT
PKG=org.dhruvanav.dhruva

# Every child closes the lock (fd 8), so a process that outlives the run
# (the adb server) never holds it.
adb() { "$ADB" "$@" 8>&-; }

usage() {
  cat <<EOF
Usage: $(basename "$0") <test>     run one end-to-end test on an emulator
       $(basename "$0") --list     list the tests

Tests are app/integration_test/e2e/<name with _>_test.dart.
How to run and add tests: docs/e2e-tests.md

Optional:
  E2E_PUSH=<dir>    copy the files in <dir> to the device before the test,
                    into the app's own files folder, under e2e-in/
  E2E_KEEP_APP=1    keep the app and its data from the last run (no fresh
                    install): to check what survives a restart
EOF
}

list() {
  for f in "$TESTS"/*_test.dart; do
    local n
    n=$(basename "$f" _test.dart)
    n=${n//_/-}
    # The comment lines after the "// e2e: <name>" line, up to the first
    # blank one.
    local about
    about=$(awk '/^\/\/ e2e: /{getline; sub(/^\/\/ /,""); print; exit}' "$f")
    printf '%-24s %s\n' "$n" "$about"
  done
}

case "${1:-}" in
  "" | -h | --help) usage; exit 2 ;;
  --list) list; exit 0 ;;
  -*) usage; exit 2 ;;
esac

NAME=$1
FILE=$TESTS/${NAME//-/_}_test.dart
if [ ! -f "$FILE" ]; then
  echo "No test '$NAME'. These are there:" >&2
  list >&2
  exit 2
fi
WAITS_ON=$(sed -n 's/^\/\/ e2e: waits on \(#[0-9][0-9]*\).*/\1/p' "$FILE" | paste -sd' ' -)

# Flutter: on PATH, else the SDK that local.properties names.
if ! command -v flutter >/dev/null; then
  fsdk=$(sed -n 's/^flutter.sdk=//p' "$APP/android/local.properties" 2>/dev/null)
  [ -n "$fsdk" ] && export PATH="$fsdk/bin:$PATH"
fi
command -v flutter >/dev/null || { echo "flutter is not on PATH." >&2; exit 1; }
command -v dhruva-build >/dev/null || { echo "dhruva-build is not on PATH (~/.local/bin)." >&2; exit 1; }
[ -x "$ADB" ] || { echo "No adb at $ADB. Set ANDROID_HOME." >&2; exit 1; }
[ -r /dev/kvm ] && [ -w /dev/kvm ] || { echo "The emulator needs /dev/kvm." >&2; exit 1; }

mkdir -p "$WORK/runs"
exec 8>"$WORK/e2e.lock"
if ! flock -n 8; then
  echo "Another e2e run is going on (lock $WORK/e2e.lock). One at a time." >&2
  exit 1
fi

# Stop the adb server at the end only if this run starts it.
adb_was_running=0
pgrep -u "$USER" -x adb >/dev/null && adb_was_running=1

RUN=$WORK/runs/$(date +%Y%m%d-%H%M%S)-$NAME
mkdir -p "$RUN/shots"
echo "Run folder: $RUN"

pids=()
emulator_up=0
cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  if [ "$emulator_up" = 1 ]; then
    echo "Shutting the emulator down."
    adb emu kill >/dev/null 2>&1
    # Wait for the emulator process to end (it saves its quick-boot
    # snapshot first), at most 60 s.
    for _ in $(seq 1 60); do
      kill -0 "$EMU_PID" 2>/dev/null || break
      sleep 1
    done
    kill "$EMU_PID" 2>/dev/null
  fi
  "$APP/android/gradlew" -p "$APP/android" --stop >/dev/null 2>&1 8>&-
  [ "$adb_was_running" = 0 ] && "$ADB" kill-server >/dev/null 2>&1
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# ---- 1. Build ----------------------------------------------------------

echo "== Building the app for x86_64 (test: $NAME)"
cd "$APP" || exit 1
flutter pub get >"$RUN/pub.log" 2>&1 || { cat "$RUN/pub.log"; exit 1; }
# Gradle: a small heap, few workers, the Kotlin compiler in-process and no
# daemon, so the desktop stays usable and nothing stays running. The Rust
# engine (always release) is built by Gradle's buildRust task; target/ and
# sccache keep it cached between runs.
gradle_args=(
  --no-daemon
  -Dorg.gradle.jvmargs="-Xmx2g -XX:MaxMetaspaceSize=768m"
  -Dorg.gradle.workers.max=4
  -Pkotlin.compiler.execution.strategy=in-process
  -Ptarget-platform=android-x64
  -Ptarget="$FILE"
)
# Flutter writes the Gradle wrapper (not in git) the first time.
if [ ! -x "$APP/android/gradlew" ]; then
  flutter build apk --config-only >"$RUN/config.log" 2>&1 ||
    { cat "$RUN/config.log"; exit 1; }
fi
# Absolute paths: dhruva-build may not keep the working folder.
if ! JOBS=3 dhruva-build "$APP/android/gradlew" -p "$APP/android" "${gradle_args[@]}" \
  app:assembleDebug app:assembleDebugAndroidTest >"$RUN/build.log" 2>&1; then
  tail -40 "$RUN/build.log"
  echo "Build failed; the whole log is $RUN/build.log" >&2
  exit 1
fi
APK=$APP/build/app/outputs/apk/debug/app-debug.apk
[ -f "$APK" ] || APK=$APP/build/app/outputs/flutter-apk/app-debug.apk
TEST_APK=$APP/build/app/outputs/apk/androidTest/debug/app-debug-androidTest.apk
for f in "$APK" "$TEST_APK"; do
  [ -f "$f" ] || { echo "Missing $f after the build." >&2; exit 1; }
done

# ---- 2. Emulator -------------------------------------------------------

if [ ! -x "$EMULATOR" ] || [ ! -d "$SDK/system-images/android-34/google_apis/x86_64" ]; then
  echo "== Installing the emulator and the Android 14 system image (first run only)"
  # `yes` accepts the licences; its broken pipe is not a failure, so check
  # what got installed instead of the exit status.
  yes 2>/dev/null | "$SDKMANAGER" --install emulator "$IMAGE" >"$RUN/sdkmanager.log" 2>&1
  if [ ! -x "$EMULATOR" ] || [ ! -d "$SDK/system-images/android-34/google_apis/x86_64" ]; then
    tail -20 "$RUN/sdkmanager.log"
    exit 1
  fi
fi
if ! "$EMULATOR" -list-avds 2>/dev/null | grep -qx "$AVD"; then
  echo "== Making the AVD $AVD"
  echo no | "$AVDMANAGER" create avd -n "$AVD" -k "$IMAGE" -d pixel_6 >"$RUN/avd.log" 2>&1 ||
    { cat "$RUN/avd.log"; exit 1; }
fi
if adb devices | grep -q "^$ANDROID_SERIAL"; then
  echo "An emulator is already on port $EMU_PORT; not starting a second." >&2
  exit 1
fi

echo "== Booting the emulator (headless)"
"$EMULATOR" -avd "$AVD" -port "$EMU_PORT" -no-window -no-audio -no-boot-anim \
  -gpu swiftshader_indirect -memory 3072 -cores 4 -camera-back none \
  >"$RUN/emulator.log" 2>&1 8>&- &
EMU_PID=$!
emulator_up=1
if ! timeout 300 "$ADB" wait-for-device shell \
  'while [ "$(getprop sys.boot_completed)" != 1 ]; do sleep 2; done'; then
  tail -20 "$RUN/emulator.log"
  echo "The emulator did not boot within 5 minutes." >&2
  exit 1
fi
for s in window_animation_scale transition_animation_scale animator_duration_scale; do
  adb shell settings put global "$s" 0
done

# ---- 3. Test chart server ----------------------------------------------

python3 "$APP/tool/e2e_chart_server.py" "$WORK/server" --public-port "$PORT" \
  >"$RUN/server.log" 2>&1 8>&- &
pids+=($!)
for _ in $(seq 1 50); do
  grep -q listening "$RUN/server.log" && break
  sleep 0.2
done
grep -q listening "$RUN/server.log" || { cat "$RUN/server.log"; echo "The test chart server did not start." >&2; exit 1; }
# The server takes a free port here; the app sees it as $PORT.
host_port=$(sed -n 's/.*listening on 127.0.0.1:\([0-9]*\).*/\1/p' "$RUN/server.log")
adb reverse "tcp:$PORT" "tcp:$host_port" >/dev/null || { echo "adb reverse failed." >&2; exit 1; }

# ---- 4. Install fresh and run ------------------------------------------

if [ "${E2E_KEEP_APP:-0}" = 1 ]; then
  # The app and its data stay from the last run: the test sees a restart.
  echo "== Installing the app over the last run's (data kept)"
  adb install -r -g "$APK" >"$RUN/install.log" 2>&1 || { cat "$RUN/install.log"; exit 1; }
  adb install -r -g "$TEST_APK" >>"$RUN/install.log" 2>&1 || { cat "$RUN/install.log"; exit 1; }
else
  echo "== Installing the app fresh"
  adb uninstall "$PKG" >/dev/null 2>&1
  adb uninstall "$PKG.test" >/dev/null 2>&1
  adb install -g "$APK" >"$RUN/install.log" 2>&1 || { cat "$RUN/install.log"; exit 1; }
  adb install -g "$TEST_APK" >>"$RUN/install.log" 2>&1 || { cat "$RUN/install.log"; exit 1; }
fi
# Files a test needs (a plugin package, data files): copied into the app's
# own files folder (files/e2e-in/), through run-as (the debug app allows it).
if [ -n "${E2E_PUSH:-}" ]; then
  [ -d "$E2E_PUSH" ] || { echo "E2E_PUSH: no folder $E2E_PUSH" >&2; exit 1; }
  echo "== Copying $E2E_PUSH to the device (files/e2e-in/)"
  adb shell run-as "$PKG" sh -c "'rm -rf files/e2e-in; mkdir -p files/e2e-in'" ||
    { echo "run-as failed." >&2; exit 1; }
  for f in "$E2E_PUSH"/*; do
    [ -f "$f" ] || continue
    b=$(basename "$f")
    adb push "$f" "/data/local/tmp/e2e-in-$b" >>"$RUN/push.log" 2>&1 &&
      adb shell "cat '/data/local/tmp/e2e-in-$b' | run-as $PKG sh -c 'cat > files/e2e-in/$b'" &&
      adb shell rm -f "/data/local/tmp/e2e-in-$b" ||
      { cat "$RUN/push.log"; echo "Could not copy $b." >&2; exit 1; }
  done
  adb shell run-as "$PKG" ls -l files/e2e-in >>"$RUN/push.log" 2>&1
fi

adb logcat -c
adb logcat -v time >"$RUN/logcat.txt" 2>&1 &
pids+=($!)
# Screenshots: the test prints "E2E_SHOT <name>" and waits 3 s.
(
  adb logcat -v raw -s flutter:I | while IFS= read -r line; do
    case "$line" in
      *E2E_SHOT\ *)
        n=${line##*E2E_SHOT }
        n=${n//[^A-Za-z0-9._-]/_}
        adb exec-out screencap -p >"$RUN/shots/device--$n.png" 2>/dev/null
        ;;
      E2E\ *) echo "  ${line#E2E }" ;;
    esac
  done
) 8>&- &
pids+=($!)

echo "== Running $NAME"
started=$(date +%s)
adb shell am instrument -w -r "$PKG.test/androidx.test.runner.AndroidJUnitRunner" \
  >"$RUN/instrument.txt" 2>&1
took=$(($(date +%s) - started))
adb pull "/sdcard/Android/data/$PKG/files/e2e-shots" "$RUN/shots/app" >/dev/null 2>&1

# ---- 5. Result ---------------------------------------------------------

python3 - "$RUN/instrument.txt" <<'EOF'
import re, sys
text = open(sys.argv[1], errors="replace").read()
ok = re.search(r"^OK \((\d+) tests?\)", text, re.M)
failed = "FAILURES!!!" in text or "INSTRUMENTATION_STATUS_CODE: -2" in text
crashed = "INSTRUMENTATION_RESULT: shortMsg" in text or "Process crashed" in text
if ok and not failed and not crashed:
    sys.exit(0)
for m in re.finditer(r"INSTRUMENTATION_STATUS: stack=(.*?)(?=INSTRUMENTATION_STATUS)", text, re.S):
    print(m.group(1).strip()[:3000])
if crashed:
    print("The app or the test runner crashed; see logcat.txt.")
if not ok and not failed and not crashed:
    print("No test result; see instrument.txt and logcat.txt.")
sys.exit(1)
EOF
rc=$?

echo
if [ "$rc" = 0 ]; then
  echo "PASSED $NAME in ${took} s."
  [ -n "$WAITS_ON" ] && echo "It says it waits on $WAITS_ON: if that bug is fixed, drop the line."
elif [ -n "$WAITS_ON" ]; then
  echo "FAILED $NAME in ${took} s: expected while $WAITS_ON is open."
  rc=3
else
  echo "FAILED $NAME in ${took} s."
fi
echo "Output, logcat and screenshots: $RUN"

# Keep the last 20 runs.
ls -1dt "$WORK"/runs/*/ 2>/dev/null | tail -n +21 | xargs -r rm -rf --
exit "$rc"
