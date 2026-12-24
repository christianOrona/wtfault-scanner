# The Android app

The phone goes to the car; the laptop with Bluetooth is slow. So the same app
also builds for Android, and the phone becomes the scanner.

It is **one app with two shells**, not two apps. The Rust core, the `/api/v1`
contract and the React interface are shared. Android only owns two things:

- **How it reaches the adapter.** A phone has no serial ports. A Kotlin plugin
  owns the Bluetooth socket and the shell installs it as the core's *platform
  link* provider, so paired adapters are listed and opened like ports.
- **Its layout.** Below 760 px wide the interface switches to a phone
  layout: a bottom bar, one main action per screen, sheets instead of side
  panels. [PHONE-UI.md](PHONE-UI.md) explains it.

If a bug ever has to be fixed twice, once per platform, the split is in the
wrong place.

## Install it on a phone

**From a release.** Each release has an `.apk` beside the Windows installers.
Open the release page on the phone, download the APK and open it. Android asks
once to allow installs from the browser or file manager. Later versions install
over it and keep your sessions.

**From any commit on main.** Every CI run builds a debug APK and keeps it for
14 days: open the run under *Actions → check*, and download
`wtfault-scanner-android-debug` from the bottom of the page. A debug build is
signed with a throwaway key, so it cannot update a release install or be
updated by one: uninstall one before installing the other.

## Connect to the adapter

1. Pair the ELM327 in Android's settings first: *Settings → Connected devices →
   Pair new device*. The PIN is usually `1234` or `0000`.
2. Open the app, choose **Real adapter**, and pick the adapter by name.
3. The first time, Android asks for the **Nearby devices** permission. It is
   needed to connect to a paired device, and it is the only permission the app
   asks for. The app never scans, so it never asks for location.

When nothing can be listed, the list says why instead of being empty:
Bluetooth off, permission not granted, nothing paired.

Only **Bluetooth Classic** adapters work, which is almost every cheap ELM327
(they appear as a COM port on Windows). Bluetooth LE-only and Wi-Fi adapters are
not supported yet.

## How it differs from the desktop

| | Windows | Android |
|---|---|---|
| Adapter link | COM port (Bluetooth SPP or USB) | Bluetooth Classic, by device |
| Where data lives | `%APPDATA%\ai-mechanic\data` | The app's private storage |
| Updates | Downloads and runs the installer | Says a new version exists; install the APK from the release page |
| Probe button | Opens each port and sends `ATZ`/`ATI` | Lists without probing: opening a Bluetooth link is slow and visible |

| Export buttons | Write to Downloads and say where | Open the share sheet; the file goes where you send it |
| Screen | Sleeps as Windows is set to | Stays on while an adapter is connected |

Sessions move between the two by themselves once both are connected to the same
Google Drive: see [SYNC.md](SYNC.md). Until then they are separate databases on
separate devices.

## Getting a session off the phone

Everything the app records is in private storage that no other app, and no
file manager, can open. So a file leaves through Android's share sheet: the
app offers it, and you pick Drive, mail or anything else installed. The app
uploads nothing itself.

- **Sessions → Export database** is everything recorded on the phone as one
  file: every session with its timestamps, readings and raw exchanges. It is
  the one to send yourself after a drive. Your VIN is in it, so keep it to
  yourself.
- **Sessions → a session → Export transcript** is that session's exchanges
  with the VIN replaced. It is the one made to pass on, and what CI replays.

On the laptop, **Sessions → Import database** and pick the file. The app
shows what it would add before keeping any of it, then merges it: the phone's
sessions are filed under the same vehicle by its VIN, so the truck's history,
its findings and its scorecard include what the phone saw. It is safe to
import the same file twice, or a later export from the same phone; only what
is missing is added. A session exported while still connected can be finished
by a later export.

To look at a copy without merging it, open it by itself:

```powershell
scripts\dev-core.ps1 -Db C:\path\to\wtfault-database-....sqlite
```

The phone has the same Import button, for going the other way. It has not
been tried there: whether Android's file picker opens from the app is unknown
until a phone runs it.

A copy offered to the share sheet stays in the app's cache for a day, so that
whatever you picked can finish reading it, and is then removed.

## Recording while driving

The screen stays on for as long as an adapter is connected. Android stops an
app whose screen has locked, which would end a recording with nothing to say
so. Mount the phone, start the recording before you move, and leave the app
on screen: switching to another app still stops it. Plug the phone in for a
long drive.

## Building it

### Once, on Windows

- **JDK 17 or newer.** `JAVA_HOME` must point at it.
- **Android SDK** in `C:\Android\sdk` (the build script's default; set
  `ANDROID_HOME` to use another place). The command-line tools are enough, no
  Android Studio needed:

  ```bash
  sdkmanager "platform-tools" "platforms;android-36" "build-tools;36.0.0" "ndk;29.0.14206865"
  ```

  The NDK version is pinned in `.github/workflows/check.yml` and
  `release.yml`; keep all three in step.
- **Rust targets:**

  ```bash
  rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
  ```

### Build

```bash
powershell -NoProfile -File scripts/build-android.ps1
```

That is a debug APK for a phone. `-Target x86_64` builds one for the emulator,
and `-Release` a signed release build. The script prints where the APK landed.

Why a script rather than `npx tauri android build`: Tauri symlinks the compiled
library into the Gradle project, and Windows only lets an ordinary user create
symlinks in **Developer Mode**. Without it, the Tauri build compiles everything
and then fails on that one step. The script notices, copies the library into
place and runs Gradle itself. With Developer Mode on, the Tauri build just
succeeds and the fallback never runs.

### Try it without a phone

```bash
sdkmanager "emulator" "system-images;android-35;google_apis;x86_64"
avdmanager create avd -n wtfault -k "system-images;android-35;google_apis;x86_64" -d pixel_7
emulator -avd wtfault
adb -s emulator-5554 install -r <the x86_64 APK>
```

The emulator has no Bluetooth to pair, so use **Virtual vehicle**. That runs the
whole core, the simulator included, on Android.

Pass `-s emulator-5554` to every `adb` command: other Android devices on the
network, such as a TV, can show up in `adb devices` too.

### The emulator checks

`scripts/android-device-tests.sh` checks what a drive needs from the phone,
minus the adapter, on a running emulator (Linux, macOS or Git Bash). CI runs it
in the `android-emulator` job on an x86_64 build:

```bash
cd apps/desktop && npx tauri android build --debug --apk --target x86_64 && cd ../..
scripts/android-device-tests.sh
```

- The device tests in `gen/android/app/src/androidTest`: the share sheet can
  hand over the export folder and nothing else (not the database), and
  `KeepScreenOn` keeps the screen on past a 10 second timeout and lets it
  sleep once cleared. The screen test uses an empty debug-only window, because
  closing the main window ends Tauri's process and the test runner closes it
  after every test.
- The installed app, over adb: a database export and a CSV export through the
  core are staged in the cache, the share sheet opens, and the app is still
  running once Back closes it. Screenshots of the sheet go to
  `gen/android/app/build/reports/share-sheet/`.

## Photos and videos for Ask

The WebView opens the camera app itself (wry's `RustWebChromeClient`), and falls
back to choosing a file without saying so when it cannot. It needs two things
from this app, and `FileProviderTest` checks both: `<queries>` for the two
camera actions in the manifest, because Android 11 hides other apps, and the
`Pictures/` folder in `res/xml/file_paths.xml`, because that is where it makes
the file the camera writes to. The `CAMERA` permission is not declared: the
camera app takes the picture. Once an app declares it, Android insists on it
being granted even for this. `MainActivity` deletes the full-size photos at the
next start. Recorded videos are the camera app's and stay in the gallery.

## Release signing

Android refuses an update signed by a different key than the installed app. So
the release key **must never change** once anyone has installed a release, and
losing it means everyone has to uninstall and reinstall.

- The keystore lives in repository secrets (`ANDROID_KEYSTORE_BASE64`,
  `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`). The release workflow
  writes it to `gen/android/keystore.properties` and Gradle signs with it.
- **Keep a backup outside the repository.** The original is in
  `%USERPROFILE%\.android-keys\` on the machine that created it. Copy that
  folder somewhere safe (a password manager or an offline drive).
- For a signed local build, copy `keystore.properties` from that folder into
  `apps/desktop/src-tauri/gen/android/`. It is gitignored.
- Without the secrets, the release workflow builds an unsigned APK and the
  release notes say that Android will not install it.

## Where things are

| | |
|---|---|
| `apps/desktop/src-tauri/gen/android/` | The Gradle project. Generated once by `tauri android init`, then edited and committed |
| `…/java/com/wtfault/scanner/BluetoothClassicPlugin.kt` | The Bluetooth socket: list, open, write, read, close. Keeps the screen on while one is open |
| `…/java/com/wtfault/scanner/KeepScreenOn.kt` | The window flag that stops the screen locking |
| `apps/desktop/src-tauri/src/android.rs` | The core's `Transport` over that plugin, and the link provider |
| `…/java/com/wtfault/scanner/SharePlugin.kt` | Opens the share sheet for one file in the app's export folder |
| `…/res/xml/file_paths.xml` | The one folder another app may be granted a read of: `cache/exports` |
| `apps/desktop/src-tauri/src/android_share.rs` | The core's file handoff over that plugin |
| `…/java/com/wtfault/scanner/DevicePlugin.kt` | The phone's name, whether its connection is metered, and opening a page in the browser |
| `apps/desktop/src-tauri/src/android_device.rs` | The core's side of that plugin, used by sync |
| `apps/api/src/handoff.rs` | The seam: how a shell with no Downloads folder hands a file over |
| `core/transport/src/platform.rs` | The seam: how a shell offers links the OS does not expose as ports |
| `…/res/xml/network_security_config.xml` | Plain HTTP to `127.0.0.1` only, which the interface needs to reach the core |
| `scripts/build-android.ps1` | The Windows build, with or without Developer Mode |

## Not done yet

- **Never run against a real adapter.** Everything above has run in the emulator
  against the virtual vehicle. The Bluetooth path needs a phone, a paired
  adapter and the truck, and until then it is unverified.
- **iOS.** iPhones cannot use Bluetooth Classic adapters at all. iOS needs a
  Bluetooth LE or Wi-Fi adapter, a Mac to build on and an Apple developer
  account.
- **Google Play.** Releases are APKs on GitHub for now.

## The app icon

`apps/desktop/src-tauri/icons/source.svg` is the one drawing every icon comes
from. Render it to `source.png` at 1024 px (any SVG renderer; resvg was used),
then from `apps/desktop` run `npx tauri icon src-tauri/icons/source.png -o src-tauri/icons`.
That writes the desktop, iOS and Android sizes, including the Android project's
`mipmap-*` folders. Android draws it as an adaptive icon: the art is the
foreground layer and `ic_launcher_background` (`#0a1629`) is behind it. Keep
anything that matters inside a circle of radius 300 around the centre, because
launchers crop to as little as the middle 66%.

## Android Auto

On the phone open **Live → Edit dashboard** with streaming stopped. Pick or
name a preset, tap a reading to change its style, color, units or limits,
then save. The first save includes starter layouts using the signals the
vehicle offers. Presets are separate for each VIN. Up to six marked readings
appear on the car display. Reopen Live dashboard there after editing.
**Layouts** switches between saved views for this visit. The separate
Warnings screen checks the saved phone dashboard.

The host controls the grid. Gauge images change with each sample, about
every 1.5 seconds. Missing samples display a dash. In Fault codes, the
parked-only **Clear codes** action asks the running phone app to read that
module again and open its review dialog. Only the phone can submit a typed
confirmation. The existing stationary and engine-off checks still apply.
If the app isn't open, use **Codes → Clear codes** on the phone.

For a side-by-side development install run
`scripts/build-android.ps1 -Preview`. This debug variant uses the package
`com.wtfault.scanner.preview`, its own data and port 8789. The APK is
`target/WTFault-Preview.apk`.

It is **sideloaded only**. Android Auto accepts a short list of kinds of app on
Google Play (navigation, places, smart-home devices, weather, media, messaging,
calling) and a scanner is none of them. The app declares itself as a
smart-home (IoT) app so Android Auto will load it from an APK.

Turn it on once, on the phone:

1. Open Android Auto's settings (*Settings → Connected devices → Connection
   preferences → Android Auto*), scroll to *Version*, and tap it ten times to
   turn on developer mode.
2. In the three-dot menu, open *Developer settings* and tick *Unknown sources*.
3. **Install the APK as if from Google Play.** *Unknown sources* does not cover
   apps built on the Car App Library, which this is: a plain `adb install`
   works on the Desktop Head Unit but is missing from a real car's app list
   (found 2026-12-16 on a Pixel 9). Android Auto admits a Car App Library app
   only when Play owns it, or when Android recorded Play as its installer
   *and* the phone's own package installer started the install.
   `adb install -i com.android.vending` does **not** work: the shell is
   recorded as the initiator, and Android Auto ignores the `-i` name (tried
   2026-12-17 in the F-250). Install with this instead, and tap Install (or
   Update) when the phone asks:

   ```powershell
   scripts\install-for-android-auto.ps1 -Serial <phone>
   ```

   It opens the phone's own package installer on the APK with Play named as
   the installer, then checks the record Android Auto reads:
   `installerPackageName=com.android.vending` and
   `initiatingPackageName=com.google.android.packageinstaller`. App data is
   kept. Every update must go through the script, or the record is replaced
   and the app drops out of the car's list. Verified 2026-12-17 on a Pixel 9
   (Android 17, Android Auto 18.1): the app appeared in *Customize launcher*
   straight away. Google's documented route is a Play internal test track,
   and a future Android Auto may tighten this check.
4. Connect to the car (or the Desktop Head Unit). WTFault is in the app list.

**The phone app has to be connected first.** The car screen is a client of the
diagnostic core the phone app runs on `127.0.0.1:8787`; it never opens the
adapter itself, because two owners of one Bluetooth socket is how a link ends
up half-closed. If the core is not running or no adapter is connected, the
car screen says so and offers *Try again*. Starting everything from the car
screen alone would mean moving the core into a foreground service; that is
not done yet.

The code is in `gen/android/app/src/main/java/com/wtfault/scanner/car/`: one
HTTP client of the same `/api/v1` the interface uses, and three template
screens.

