#!/usr/bin/env bash
set -euo pipefail

API_LEVEL="${1:?Usage: emulator-smoke-test.sh <api-level>}"
APK="$(ls test-apk/SanjeVibe-v*-android-x86_64-test.apk | head -n 1)"
if [ -z "${APK}" ] || [ ! -f "${APK}" ]; then
  echo "::error::Could not find x86_64 test APK under test-apk/"
  exit 1
fi

echo "Installing ${APK} on API ${API_LEVEL} emulator..."
adb install -r "${APK}"
echo "=== Installed Package Version ==="
adb shell dumpsys package com.sanjevibe.app | grep -E "versionCode|versionName" || true
adb logcat -c

dump_evidence() {
  adb exec-out screencap -p > "emulator-api-${API_LEVEL}.png" || true
  adb logcat -b crash -d > "crash-api-${API_LEVEL}.log" || true
  adb logcat -d | grep -E "FATAL EXCEPTION|AndroidRuntime|UnsatisfiedLinkError|SIGABRT|SIGSEGV|FORTIFY|panicked at|SanjeVibe|tauri|wry" > "filtered-api-${API_LEVEL}.log" || true
  echo "=== Crash Buffer ==="
  cat "crash-api-${API_LEVEL}.log" || true
  echo "=== Filtered Logcat (tail 80) ==="
  tail -n 80 "filtered-api-${API_LEVEL}.log" || true
}
trap dump_evidence EXIT

# 1. Cold launch & 15s stability check
adb shell am start -W -n com.sanjevibe.app/.MainActivity
sleep 15
PID1="$(adb shell pidof com.sanjevibe.app || true)"
echo "Cold launch PID: ${PID1}"
test -n "${PID1}"

# 2. Background & resume check
adb shell input keyevent KEYCODE_HOME
sleep 3
adb shell am start -W -n com.sanjevibe.app/.MainActivity
sleep 5
PID2="$(adb shell pidof com.sanjevibe.app || true)"
echo "Resumed PID: ${PID2}"
test -n "${PID2}"

# 3. Force-stop & cold relaunch (catches logger re-init bugs)
adb shell am force-stop com.sanjevibe.app
sleep 2
adb shell am start -W -n com.sanjevibe.app/.MainActivity
sleep 10
PID3="$(adb shell pidof com.sanjevibe.app || true)"
echo "Cold relaunch PID: ${PID3}"
test -n "${PID3}"

# 4. Capture & validate evidence
dump_evidence
trap - EXIT
if grep -qE "FATAL EXCEPTION|UnsatisfiedLinkError|SIGABRT|SIGSEGV|FORTIFY|panicked at" "crash-api-${API_LEVEL}.log" "filtered-api-${API_LEVEL}.log"; then
  echo "::error::Crash, FORTIFY abort, or Rust panic detected in Android emulator logcat!"
  exit 1
fi
