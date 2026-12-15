#!/usr/bin/env bash
# What a drive needs from the phone, checked on Android, minus the adapter (#64).
#
# 1. The device tests in gen/android/app/src/androidTest: which files the share
#    sheet may hand over, and the screen staying on.
# 2. The real app, end to end: launch it, ask its core for a database export
#    and a CSV export, and check that each is staged and the share sheet comes
#    up, and that the app is still there once the sheet is dismissed.
# 3. Pictures of the phone layout on the virtual vehicle (not a test).
#
# Runs against the one emulator or phone adb sees. Needs an x86_64 build first,
# which also writes Tauri's generated Gradle files:
#   (cd apps/desktop && npx tauri android build --debug --apk --target x86_64)
# Used by the android-emulator job in .github/workflows/check.yml. Screenshots
# of the share sheet go to gen/android/app/build/reports/share-sheet/, and
# pictures of each phone screen (3, not a test) to .../reports/phone-ui/.
set -u
android="$(cd "$(dirname "$0")/../apps/desktop/src-tauri/gen/android" && pwd)"
cd "$android"
pkg=com.wtfault.scanner
shots=app/build/reports/share-sheet
mkdir -p "$shots"
failed=0

fail() {
  echo "FAILED: $*"
  failed=1
}

dump_log() {
  adb logcat -d -v time > app/build/reports/logcat.txt || true
  echo "::group::Crashes and panics"
  grep -n -E -A40 'FATAL EXCEPTION|panicked|Fatal signal' app/build/reports/logcat.txt | head -300
  echo "::endgroup::"
  echo "::group::The app's own log"
  grep -E 'RustStdoutStderr|Tauri/|AndroidRuntime' app/build/reports/logcat.txt | tail -200
  echo "::endgroup::"
}

in_front() {
  local deadline=$((SECONDS + 15))
  while ((SECONDS < deadline)); do
    if adb shell dumpsys activity activities | grep ResumedActivity | grep -q "$1"; then
      return 0
    fi
    sleep 0.5
  done
  echo "In front:"
  adb shell dumpsys activity activities | grep ResumedActivity
  adb shell dumpsys power | grep -E 'mWakefulness=' || true
  return 1
}

# Close the share sheet the way a person does, with Back.
dismiss_share_sheet() {
  for _ in 1 2 3; do
    adb shell input keyevent KEYCODE_BACK
    sleep 1
    adb shell dumpsys activity activities | grep ResumedActivity | grep -q ChooserActivity || return 0
  done
  return 1
}

# --- 1. Device tests ---------------------------------------------------------
adb logcat -c || true
if ! ./gradlew :app:connectedX86_64DebugAndroidTest -x rustBuildX86_64Debug; then
  echo "::group::Test results"
  find app/build/outputs/androidTest-results -name '*.xml' -exec cat {} +
  echo "::endgroup::"
  fail "device tests"
  dump_log
fi

# --- 2. The app, end to end --------------------------------------------------
apk=$(ls app/build/outputs/apk/x86_64/debug/*.apk | head -1)
echo "Installing $apk"
adb install -r "$apk" > /dev/null || { fail "install"; exit 1; }
# Screen on and unlocked for the rest: the screen test above let it sleep, and
# a sleeping device drops key presses. An emulator is always "plugged in".
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell svc power stayon true
adb logcat -c || true
adb shell am start -W -n "$pkg/.MainActivity" > /dev/null

# The core logs the address it took: the preferred port, or another when that
# one is busy.
port=""
for _ in $(seq 1 60); do
  port=$(adb logcat -d | grep 'starting the diagnostic core in-process' | grep -o '127\.0\.0\.1:[0-9]*' | tail -1 | cut -d: -f2)
  [ -n "$port" ] && break
  sleep 1
done
[ -n "$port" ] || { fail "the core never said where it is listening"; dump_log; exit 1; }
adb forward tcp:18787 "tcp:$port" > /dev/null
core=http://127.0.0.1:18787
for _ in $(seq 1 30); do
  curl -sf "$core/api/v1/health" > /dev/null && break
  sleep 1
done

# post PATH BODY: the JSON reply, or a failure.
post() {
  curl -sS -X POST -H 'Content-Type: application/json' --data "$2" -w '\n%{http_code}' "$core$1"
}

# check_export NAME REPLY: the reply says it was shared and staged in the cache.
check_export() {
  local body code
  body=$(printf '%s' "$2" | sed '$d')
  code=$(printf '%s' "$2" | tail -n1)
  echo "$1 -> $code $body"
  [ "$code" = 200 ] || { fail "$1 answered $code"; return 1; }
  printf '%s' "$body" | python3 -c '
import json, sys
d = json.load(sys.stdin)
assert d["shared"] is True, "not offered to the share sheet"
assert d["directory"].endswith("/'"$pkg"'/cache/exports"), "staged in " + d["directory"]
assert d["bytes"] > 0, "empty"
' || { fail "$1 reply"; return 1; }
}

echo "--- database export"
reply=$(post /api/v1/export/database '{"filename":"emulator-check.sqlite"}')
if check_export "database export" "$reply"; then
  head=$(adb shell run-as "$pkg" head -c 15 cache/exports/emulator-check.sqlite)
  [ "$head" = "SQLite format 3" ] || fail "the staged copy is not a SQLite database: '$head'"
  if in_front ChooserActivity; then
    sleep 1
    adb exec-out screencap -p > "$shots/database-export.png" || true
  else
    fail "the share sheet did not come up for the database export"
  fi
  dismiss_share_sheet || fail "Back did not close the share sheet"
  in_front "$pkg/.MainActivity" || fail "the app did not come back after the share sheet"
  curl -sf "$core/api/v1/health" > /dev/null || fail "the core stopped answering after the share sheet"
fi

echo "--- CSV export"
csv='code,status\r\nP0269,confirmed\r\n'
reply=$(post /api/v1/export "{\"filename\":\"emulator-check.csv\",\"content\":\"$csv\"}")
if check_export "CSV export" "$reply"; then
  staged=$(adb shell run-as "$pkg" cat cache/exports/emulator-check.csv | tr -d '\r')
  [ "$staged" = "$(printf 'code,status\nP0269,confirmed')" ] || fail "the staged CSV is not what was sent: '$staged'"
  if in_front ChooserActivity; then
    sleep 1
    adb exec-out screencap -p > "$shots/csv-export.png" || true
  else
    fail "the share sheet did not come up for the CSV export"
  fi
  dismiss_share_sheet || fail "Back did not close the share sheet"
  in_front "$pkg/.MainActivity" || fail "the app did not come back after the share sheet"
fi


# --- 3. Pictures of the phone layout -----------------------------------------
# Not a test: screenshots of each phone screen against the virtual vehicle, so
# a layout change can be looked at without a phone. A step that cannot find its
# button says so and the pictures carry on; nothing here fails the job.
phone_ui=app/build/reports/phone-ui
mkdir -p "$phone_ui"

# tap TEXT: tap the on-screen element whose text or description is TEXT. The
# WebView's own accessibility tree is what uiautomator reads, so this finds the
# app's buttons by their words rather than by guessed coordinates.
tap() {
  adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1
  adb exec-out cat /sdcard/ui.xml > "$phone_ui/last-ui.xml" 2>/dev/null
  local at
  at=$(python3 - "$1" "$phone_ui/last-ui.xml" <<'PY'
import re, sys, xml.etree.ElementTree as ET
want, path = sys.argv[1], sys.argv[2]
try:
    root = ET.parse(path).getroot()
except Exception:
    sys.exit(0)
hits = []
for n in root.iter("node"):
    words = [(n.get("text") or "").strip(), (n.get("content-desc") or "").strip()]
    if want in words:
        m = re.findall(r"\d+", n.get("bounds") or "")
        if len(m) == 4:
            x1, y1, x2, y2 = map(int, m)
            if x2 > x1 and y2 > y1:
                hits.append(((x1 + x2) // 2, (y1 + y2) // 2))
if hits:
    # The bottom-most match: the nav button rather than a heading of the same name.
    x, y = max(hits, key=lambda p: p[1])
    print(x, y)
PY
)
  if [ -z "$at" ]; then
    echo "phone pictures: no \"$1\" on screen"
    return 1
  fi
  adb shell input tap $at
  sleep "${2:-2}"
}

shot() {
  adb exec-out screencap -p > "$phone_ui/$1.png" || echo "phone pictures: no picture of $1"
}

back() {
  adb shell input keyevent KEYCODE_BACK
  sleep 1.5
}

echo "--- phone layout pictures"
adb shell wm size
adb shell wm density
in_front "$pkg/.MainActivity" || adb shell am start -W -n "$pkg/.MainActivity" > /dev/null
sleep 2
shot 01-connect
if tap "Virtual vehicle" 1 && tap "Connect" 10; then
  shot 02-check
  tap "Connected" && { shot 03-connection-sheet; back; }
  tap "Codes" 3 && shot 04-codes
  tap "Whole car" && shot 05-whole-car
  tap "Live" && shot 06-live
  tap "Start" 6 && shot 07-live-running
  tap "Stop" 1 || true
  tap "Guided tests" && shot 08-guided-tests
  tap "Ask" && shot 09-ask
  tap "More" && shot 10-more
  tap "Sessions" 3 && shot 11-sessions
  back && shot 12-back-to-more
  tap "App settings" 3 && shot 13-app-settings
  back; back && shot 14-back-to-check
else
  echo "phone pictures: could not connect to the virtual vehicle from the screen"
fi
ls "$phone_ui"

adb shell pidof "$pkg" > /dev/null || fail "the app is no longer running"

adb shell svc power stayon false
if [ "$failed" != 0 ]; then
  dump_log
  exit 1
fi
echo "All Android checks passed."
