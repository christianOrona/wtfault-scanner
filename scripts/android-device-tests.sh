#!/usr/bin/env bash
# Run the device tests in gen/android/app/src/androidTest on the one running
# emulator or phone, and when they fail, print what the device logged: a
# crashed app ends the run with "Process crashed" and nothing else.
#
# Needs an x86_64 build first, which also writes Tauri's generated Gradle files:
#   (cd apps/desktop && npx tauri android build --debug --apk --target x86_64)
# Used by the android-emulator job in .github/workflows/check.yml.
set -u
cd "$(dirname "$0")/../apps/desktop/src-tauri/gen/android"

adb logcat -c || true
if ./gradlew :app:connectedX86_64DebugAndroidTest -x rustBuildX86_64Debug; then
  exit 0
fi

echo "::group::Test results"
cat app/build/outputs/androidTest-results/connected/debug/flavors/x86_64/*.xml 2>/dev/null \
  || find app/build/outputs/androidTest-results -name '*.xml' -exec cat {} +
echo "::endgroup::"

adb logcat -d -v time > logcat.txt || true
echo "::group::Crashes and panics"
grep -n -E -A40 'FATAL EXCEPTION|panicked|Fatal signal|backtrace:' logcat.txt | head -400
echo "::endgroup::"
echo "::group::The app's own log"
pid_lines=$(grep -E 'com\.wtfault\.scanner|RustStdoutStderr|Tauri|wtfault|aim_' logcat.txt | tail -300)
echo "$pid_lines"
echo "::endgroup::"
exit 1
