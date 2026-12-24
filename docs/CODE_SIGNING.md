# Code signing policy

Written for free code signing by [SignPath.io](https://signpath.io), with a
certificate from [SignPath Foundation](https://signpath.org). See the status below.

> **Status: not signed.** The SignPath Foundation route described below did not
> go ahead, and how releases will be signed is not decided yet. Releases are
> built by the same workflow but are **not signed**, and each release says so.
> Windows SmartScreen warns before an unsigned installer runs. This notice is
> removed once signed releases ship.

---

## What is signed

Only files built from this repository's source by its own continuous
integration, from a tagged commit:

| File | What it is |
|---|---|
| `WTFault Scanner.exe` | The desktop application. Signed before it is packaged, so the copy inside each installer is signed too. |
| `WTFault.Scanner_<version>_x64-setup.exe` | The NSIS installer. |
| `WTFault.Scanner_<version>_x64_en-US.msi` | The MSI installer. |

Nothing else is signed. In particular: nothing built on a developer's machine,
no third-party component, and no build of anybody else's code. The uninstaller
the NSIS installer writes at install time is generated on the user's machine and
is not signed.

## How a release is built and signed

Everything happens in [`.github/workflows/release.yml`](../.github/workflows/release.yml),
on a GitHub-hosted Windows runner, and the whole run is public in the
repository's Actions tab.

1. A maintainer pushes a tag `vX.Y.Z` to a commit on `main`.
2. The workflow checks the tag matches every version number in the repository,
   then builds from that commit with the pinned Rust toolchain
   (`rust-toolchain.toml`) and the committed lockfiles (`Cargo.lock`,
   `package-lock.json`). No build cache is used.
3. The application executable is uploaded to SignPath, which verifies it was
   produced by this repository's workflow run before signing it.
4. The signed executable is packaged into both installers, and the installers
   are signed the same way.
5. The workflow checks every signature — including the executable unpacked from
   inside each installer — and fails if any file is not signed by SignPath
   Foundation.
6. The installers and a `SHA256SUMS.txt` are attached to a **draft** release.
7. A maintainer reviews the draft and publishes it. Nothing is ever published
   automatically, because the application's updater offers the latest published
   release to people who already have it installed.

Every signing request under the release policy is approved by hand in SignPath
by an approver listed below, after checking that it came from the expected tag
and workflow run.

The artifact configurations SignPath applies are kept for review in
[`.signpath/artifact-configurations/`](../.signpath/artifact-configurations/).

## Team roles

This is a one-person project, so one person holds every role. Changes from
anyone else are merged only after the maintainer has reviewed them. The default
branch is protected by a repository ruleset: it cannot be deleted or
force-pushed, and changes reach it through pull requests. Only the maintainer
can bypass it.

| Role | Who | Responsibility |
|---|---|---|
| Committer | [Christian Orona](https://github.com/christianOrona) | May push to the repository. |
| Reviewer | [Christian Orona](https://github.com/christianOrona) | Reviews and merges every change from anybody else. |
| Approver | [Christian Orona](https://github.com/christianOrona) | Approves each signing request in SignPath. |

Every account holding one of these roles uses multi-factor authentication on
both GitHub and SignPath.

## Privacy policy

This program will not transfer any information to other networked systems unless
specifically requested by the user or the person installing or operating it,
**with the exceptions listed below**. They are listed individually so none of
them has to be inferred.

### What it does without being asked

- **Checks for a newer version** a few seconds after it starts, by asking
  GitHub's public API for this repository's latest release
  (`api.github.com/repos/christianOrona/wtfault-scanner/releases/latest`). No
  vehicle data, identifier or setting is sent; GitHub sees an ordinary web
  request from the computer's address.
- **To NHTSA's vPIC service**, when a car is connected that has not been looked
  up before: the first eleven characters of its VIN, over HTTPS, to
  `vpic.nhtsa.dot.gov`, a free public service of the US National Highway Traffic
  Safety Administration, which answers with the make, model, model year, engine,
  fuel and body. **The last six characters are the vehicle's serial number and
  are not sent**, so the request says what kind of vehicle it is and not which
  one. The reply is kept on the device against the whole VIN, so each vehicle is
  looked up once.
- **To GitHub, for OBDb's community signal set**, after that: a request over
  HTTPS to `raw.githubusercontent.com` for the file OBDb publishes for that make
  and model (for example `OBDb/Mazda-3`), and for the make when the model has
  none. It carries no VIN and nothing else about the vehicle or the person.
  GitHub receives it under its own privacy policy. The file is kept with its
  CC BY-SA 4.0 attribution and asked for again after 30 days.
- **To NHTSA's recall service**, after that: a request over HTTPS to
  `api.nhtsa.gov` with the make, model and model year, and nothing else. The
  list is kept and asked for again after seven days.

  These three happen by themselves when a car is connected. **Settings >
  Looking a car up > Only when I ask** turns that off, and then nothing is sent
  unless the person presses **Look this car up** on the vehicle's card.
- **During installation only, if the Microsoft Edge WebView2 runtime is missing**
  — it ships with Windows 10 and 11, so this is rare — the installer downloads
  and runs Microsoft's WebView2 bootstrapper, which the application needs to
  draw its window. That download is Microsoft's, from Microsoft.

### What it sends when a person asks it to

- **Downloads a newer installer**, when the check above has found one and the
  person presses **Download**, from this repository's GitHub release, along
  with its detached Ed25519 signature and the release's `SHA256SUMS.txt`.
  The updater requires a valid signature under the embedded key. The installer
  is kept only if its
  SHA-256 matches that file and the digest GitHub reports for it, each where
  it is given, and at least one is required. It is installed only when they
  then press **Install and restart**.

- **To the AI model provider the person configured** — and only once they have
  configured one and asked a question or started an inspection: the question,
  readings and fault codes from the connected vehicle, what the application has
  recorded about that vehicle, and a description of the adapter. Whether the
  vehicle's VIN is included is a setting, **Keep it on my own network** by
  default: sent to a model running on this computer or the person's own network,
  withheld from any other. A hosted provider (for example Anthropic or xAI)
  receives this data under its own privacy policy; a local one (for example
  Ollama) keeps it on hardware the person controls. No provider is configured
  after installation. **Photos and videos the person attaches to a question** go
  with it, a video as still pictures without sound. Where and when they were
  taken, and on what, is removed first; what can be seen in them, such as a
  license plate, is not. They are kept in the open conversation only and are
  never part of a report, a transcript or device sync. **The words of a chat
  are kept** on the device, with the car they are about, until the person
  deletes the chat in *Ask* → *Past chats*, and go to the provider again only
  when that chat is continued. They are never part of a report or a
  transcript.
- **To OpenRouter, when the person has chosen it as the model provider**: the
  same data as for any hosted provider above, over HTTPS to `openrouter.ai`,
  which passes it on to whichever company serves the model. The VIN is withheld
  by default, as for every provider that is not on the person's own network.
  **Free models are often served by companies that keep, and may train on,
  what they are sent**; OpenRouter's model pages say which do, and its privacy
  settings can exclude them. Requests carry the headers OpenRouter asks apps to
  send (`HTTP-Referer` naming this project's repository, and `X-Title: WTFault
  Scanner`), which identify the app and nothing about the person or vehicle.
  To choose among the free models, the app also reads OpenRouter's public
  model list (`openrouter.ai/api/v1/models`, no key sent), at most once an hour
  while OpenRouter is in use, and the **Test** button checks the key at
  `openrouter.ai/api/v1/key`.
- **To an address the person enters** when importing a vehicle profile from a
  URL: a request for that file, over HTTPS, with nothing attached.
- **A problem report, when the person presses Send**: the report text exactly
  as it is shown on screen, the application's version and the operating
  system, posted to the report address described below. By default VINs are
  reduced to manufacturer and model year, and the person's user name and home
  folder are taken out of file paths; the screen says what was taken out, and
  the person can turn that off. Nothing is sent automatically. This project's
  report endpoint keeps the text, version, platform and time of arrival as one
  file, and not the address it came from. See `docs/REPORTS.md`.
- **What a vehicle taught, when the person presses Send** on it: the findings
  measured on the connected vehicle, naming it by make, model and model year
  and never by VIN, through the same report address and the same withholding.
- **One session's transcript, when the person presses Send transcript** on that
  session: every command sent to the adapter and every reply to it, each with its
  date and time, and a summary of the vehicle and of what was found, with the
  application's version and the operating system, to the same report address.
  What the person typed is not included.
  That includes the fault codes, readings, module serial and part numbers and
  as-built data read from the vehicle during the session. The VIN's serial
  number is always replaced with zeros, leaving the manufacturer, model year
  and plant, and this cannot be turned off; if a VIN the application has
  recorded is still found in the text, nothing is sent. **Export transcript**
  saves the same text to a file, to read first.

- **To the person's own Google Drive, once they have connected it** in *Settings*
  → *Your devices*: everything the application has recorded, to a folder named
  WTFault, over HTTPS to `www.googleapis.com`. That includes **VINs**, what was
  learned about each vehicle, checkups, names and dashboards, as-built files,
  the words of the person's chats with the assistant, and every recorded
  session. The screen says so before connecting. After that
  it is sent and fetched by itself: after the application opens, every 15
  minutes while it is open, and after a vehicle is disconnected. **Sync by
  itself** in the same place turns that off, and **Disconnect this device** ends
  it. Google keeps the files under its own privacy policy. Signing in goes to
  `oauth2.googleapis.com`; the application can reach only the files it made.
  API keys and settings are never included. See `docs/SYNC.md`.
- **To the AI model provider, while a Google Drive is connected**: facts recorded
  about a vehicle that do not agree with each other, with their dates and the
  devices' names, and **never the VIN**, so that the model can say how they fit
  together. **Let the AI sort out facts that differ** turns that off. Without a
  connected Drive it happens only when the person presses **Sort out with AI**.

Problem reports, what a vehicle taught and transcripts go to **one report address**: the one the person saved in
Settings, or otherwise the one the application was started or built with.
**Releases from 0.9.1 on are built with `https://reports.christianorona.com`**, a
server run by the project's owner at home and reached through Cloudflare, which
passes it on. Only the owner can read what arrives there. It is used to fix the
app, may be read with the help of an AI model, and a recording may become one of
the project's public tests. It is kept until the owner deletes it: to have
something deleted, open an issue with the reference shown after sending. A build
with no address has no Send buttons. Whoever runs an address receives what is
sent. It is sent over HTTPS, with two exceptions: an address on the same
computer, and, only if the person turns on **Allow an address on my own network
without HTTPS**, an address on their own network. What is sent to the second is
not encrypted on the way, and the application says so beside the address and
beside the Send button.

### What it never sends

- No analytics, telemetry, automatic crash reports or usage statistics, to
  anybody.
- Problem reports, what a vehicle taught and session transcripts leave only
  when the person presses Send on that one item, as above. Otherwise session
  history and recorded findings stay on the computer, and in the person's own
  Google Drive when they have connected it.
- As-built files imported from the manufacturer are never sent to the report
  address.

### What it keeps on the computer

In the user's application data folder (`%APPDATA%\ai-mechanic` on Windows):

| | |
|---|---|
| `data\sessions.sqlite` | Every session: readings, fault codes, the adapter exchange behind them, VINs, recorded findings, imported as-built files, vPIC replies for VINs that were looked up, recall lists by model, the last checkup of each car. |
| `data\providers.json` | Model provider settings, and the report address if one was saved. API keys are stored in the operating system's credential store where one exists; the settings screen states where each key is actually kept. |
| `data\logs\` | Application logs, used when reporting a problem. |
| `data\profiles\` | Vehicle profile files the person added, and OBDb community signal sets (in `catalog\obdb\`, each with its attribution file). |

### On Android

The Android app is the same program and everything above applies to it, with
these differences:

- **Nothing is sent over Bluetooth except to the adapter the person picked.**
  The app asks for one permission, **Nearby devices**, and uses it only to
  connect to an adapter already paired in Android's settings. It never scans for
  devices and never asks for location.
- **The update check** still asks GitHub for the latest release, but the app
  never downloads or installs anything itself. A newer version is installed by
  the person, from the release page.
- **The same files** are kept in the app's private storage, which other apps
  cannot read. Android has no credential store the app can use, so **API keys
  are kept in `providers.json`**, and the settings screen says so. Uninstalling
  the app deletes all of it.

## What it does to the computer and to a vehicle

**The computer.** The NSIS installer installs for the current user, under
`%LOCALAPPDATA%`; the MSI is the alternative for managed installs. Either adds
shortcuts to start the application, and installs Microsoft's WebView2 runtime
only if it is missing. The application changes no system settings and installs
no service, driver or background task; it runs only while its window is open.
It is removed like any other program, from Windows Settings → Apps, using the
installer it came with; the data folder above can be deleted afterwards to
remove everything it recorded.

**A vehicle.** This is a diagnostic tool, in the same category as the scan tools
workshops use. Through a standard OBD-II adapter plugged in by the person, it:

- **reads** — identification, fault codes, live sensor data, self-test results,
  configuration records — which needs no confirmation;
- **clears fault codes** and **changes configuration settings** such as a horn
  chirp or door-lock behaviour, only when a person types a confirmation and only
  with the engine off and the vehicle stopped. A setting can be changed only
  where its location has been recorded, and it is read back afterwards. Every
  request and answer is recorded in the session log.

It cannot program or flash modules — that capability is compiled out — and it
changes nothing in the braking, steering, throttle or airbag systems,
immobilisers or keys, though it can read their fault codes. It does not bypass
or defeat vehicle security, and has no means to: it contains no security key
algorithm and no code that sends a key. The AI assistant can read and explain,
but cannot reach any path that writes to a vehicle.

The full rules are in [`docs/SAFETY.md`](SAFETY.md).

## Verifying a download

Right-click the file → **Properties** → **Digital Signatures**: the signer is
**SignPath Foundation**. Or, in PowerShell:

```powershell
Get-AuthenticodeSignature '.\WTFault.Scanner_0.4.3_x64-setup.exe' |
  Format-List Status, SignerCertificate
```

`Status` should be `Valid`. Checksums for every file are in the release's
`SHA256SUMS.txt`:

```powershell
(Get-FileHash '.\WTFault.Scanner_0.4.3_x64-setup.exe' -Algorithm SHA256).Hash
```

## Releasing (maintainers)

Configure the [update signing keys](SECURITY.md#windows-updates-and-release-configuration)
before tagging. Every tagged Windows build requires these keys, even when
SignPath is disabled. Check the draft includes a matching `.sig` for each
Windows installer.

1. Bump the version in `Cargo.toml`, `apps/desktop/package.json`,
   `apps/desktop/src-tauri/Cargo.toml` and `apps/desktop/src-tauri/tauri.conf.json`.
   The workflow refuses a tag that does not match all four.
2. Move the `[Unreleased]` changelog entries under `## [X.Y.Z] — date`. The
   release notes are taken from that section, and the updater shows them to
   people before they install.
3. Run `scripts/check.ps1`, commit, and push to `main`.
4. `git tag vX.Y.Z && git push origin vX.Y.Z`.
5. Approve the two signing requests in SignPath when they appear — the
   executable first, then the installers.
6. Check the draft release, give it a title, and publish it.

A dry run without releasing anything: **Actions → release → Run workflow**, with
signing `none` or `test-signing`.

## Reporting a problem with a signed file

If a file signed for this project looks wrong — signed but not built from this
repository, or behaving in a way this page does not describe — open an issue, or
contact the maintainer directly if it is sensitive. It can also be reported to
[SignPath Foundation](https://signpath.org).
