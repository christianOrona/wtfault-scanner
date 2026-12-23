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
here="$(cd "$(dirname "$0")" && pwd)"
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
# Granted before launch. The app lists paired adapters as it opens, which makes
# Android ask for this, and the prompt lands on top of the share sheet or the app
# depending on how fast the emulator is. Android 11 and older has no such
# permission to grant, and never asks.
if [ "$(adb shell getprop ro.build.version.sdk | tr -d '\r')" -ge 31 ]; then
  adb shell pm grant "$pkg" android.permission.BLUETOOTH_CONNECT ||
    fail "could not grant the Bluetooth permission"
fi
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


adb shell pidof "$pkg" > /dev/null || fail "the app is no longer running"

# --- 3. Pictures of the phone layout -----------------------------------------
# Not a test: each phone screen against the virtual vehicle, so a layout change
# can be looked at without a phone. It never fails the job.
echo "--- phone layout pictures"
node "$here/android-phone-pictures.mjs" "$pkg" app/build/reports/phone-ui ||
  echo "phone pictures: the picture script stopped"

adb shell svc power stayon false
if [ "$failed" != 0 ]; then
  dump_log
  exit 1
fi
echo "All Android checks passed."
