#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Non-destructive, secret-redacted Android physical-device diagnostic collector.
# Never uninstalls the app, clears user data, or prints credentials/cookies/emails.
set -euo pipefail

pkg=com.sanjevibe.app
serial=${1:-}
adb_args=()
if [[ -n "$serial" ]]; then
  adb_args=(-s "$serial")
fi

command -v adb >/dev/null || { echo "adb not found"; exit 1; }
echo "=== DEVICES ==="
adb devices -l
echo "=== PACKAGE ==="
adb "${adb_args[@]}" shell dumpsys package "$pkg" | grep -E 'versionCode=|versionName=|lastUpdateTime=' | head -5 || true
echo "=== MEMORY ==="
adb "${adb_args[@]}" shell dumpsys meminfo "$pkg" | grep -E 'TOTAL PSS:|TOTAL RSS:|TOTAL SWAP PSS:|Native Heap:|Dalvik Heap:|Graphics:' | head -8 || true
echo "=== CPU ==="
adb "${adb_args[@]}" shell dumpsys cpuinfo | grep -i sanjevibe | head -5 || echo "0% (idle)"
echo "=== GRAPHICS ==="
adb "${adb_args[@]}" shell dumpsys gfxinfo "$pkg" | grep -E 'Total frames rendered|Janky frames|50th percentile|90th percentile|95th percentile|99th percentile' | head -8 || true
echo "=== MEDIA SESSION ==="
adb "${adb_args[@]}" shell dumpsys media_session | grep -iA 8 sanjevibe | head -12 || true
echo "=== WAKE LOCKS ==="
adb "${adb_args[@]}" shell dumpsys power | grep -iE 'AudioMix|sanjevibe' | head -10 || true
echo "=== CRASH BUFFER ==="
adb "${adb_args[@]}" logcat -d -b crash | grep -i sanjevibe || echo "No matching crash lines, or crash log unavailable"
echo "=== PLAYBACK TRACES (REDACTED) ==="
adb "${adb_args[@]}" logcat -d -s 'SanjeVibe:*' \
  | grep -E 'playback_natural_end|playback_handoff|playback_output_stalled|playback_trace|playback_first_callback|playback_stabilized|Deck [01] loading|WARN|ERROR|prewarm' \
  | sed -E 's/(token|cookie|auth|email|SID|SAPISID|visitorData)=[^ &;]+/\1=<REDACTED>/gi' \
  | tail -60 || true
