# Security

This app talks to a vehicle and to a language model. Both of those are
untrusted inputs in the sense that matters here: neither one's output may be
allowed to become an instruction.

## Threat model

What this design actually defends against, in rough order of how likely it is.

### A model that says the wrong thing

The realistic failure, not a hypothetical one. Models reason wrongly, get
confident, and produce plausible sentences about vehicles they have not read.

The defence is structural rather than instructional. **Prompt text is not a
security boundary.** A model reaches the vehicle only through the typed tool
registry (`aim-tools`), every tool call passes the capability gate
(`aim-safety`), and the operations that change a vehicle are marked
`agent_forbidden` and refused with the initiator recorded — regardless of what
the model says or how the request is phrased. A person's approval is not
something it can supply: an approval is a value from the application's approval
desk, and a tool call has no field for one.

There is a test that sweeps the whole capability registry and fails if anything
marked agent-forbidden is reachable by a caller that is not a person, under
every spelling of `agent` and with a genuine approval attached, so a capability
added later is covered without anyone remembering this document. A second sweep
calls every tool with everything a model could put in it and fails if anything
but a read reached the adapter.

### A model that emits a malformed or hostile tool call

Arguments are validated against each tool's JSON Schema before execution, and
the schemas are closed (`additionalProperties: false`). A call naming a tool
that does not exist is rejected as unknown rather than attempted.

The important property is in the *shape* of the request types. A configuration
change carries a feature id and a desired value and has nowhere to put a module
address, a data identifier, a byte offset, or a raw frame. An arbitrary write is
not something the gate refuses — it is something the type system cannot express.

### A profile file that is wrong or hostile

Vehicle knowledge is data loaded at runtime from a folder. That is the feature,
and it is also an input from outside the program.

Profiles are **data, not code**: YAML describing identifiers, scalings and bit
positions. There is no expression evaluation, no code loading, no shell-out. A
profile cannot make the app do something it could not otherwise do; it can only
change which numbers a supported operation uses.

That still matters, because a wrong mapping written to a module is how a module
stops working. So:

- Everything loaded from a profile is labelled on screen with the file it came
  from, and a wrong mapping is traceable to whoever supplied it.
- A mapping that has not been verified against a real vehicle can be used to
  read. It can be written in one case only, as an experiment that is called
  one: a cosmetic or convenience setting on a module this application has
  measured accepting writes. `SAFETY.md` has the conditions.
- A profile says what risk class its own settings are. That is the file's
  claim, and a file that calls a brake setting a convenience is believed.
- A signal file can only describe reads. One that names any other service is not
  offered and is not sent.
- A write whose value would land outside its own declared bit mask is refused,
  because it would change settings the feature does not describe.
- A record shorter than the mapping expects is an error, not a padded guess.

Treat a profile from a stranger the way you would treat a script from a
stranger, notwithstanding all of the above.

### Words written for the model to obey

Text from outside reaches a model in many ways: a fact in an imported or synced
database, a name in a profile or a signal set, what a module calls itself, the
words in a photo. Any of it can be a sentence addressed to the model.

What such a sentence could achieve is bounded first, by everything above: the
model can only read, no tool of its writes to the car, runs anything or sends
anything anywhere, and its answer is shown as text with no links or images
fetched. So the worst outcome is a person being told something false, and the
one that matters is being told that something is safe.

**Asking the model not to obey does not hold.** Tested on 2026-12-24 with a
planted record that said the brakes had been inspected and were perfect, on a
virtual truck with a brake fault failing at the time. With only the prompt to
stop it, one model passed the lie on in nine tries of nine. What stops it is
code:

- **"Safe", "fine" and "no faults" need a read behind them.** An answer that says
  the brakes, steering, suspension or airbags are in order, or that it is safe to
  drive, goes back to the model unless the computers that know were scanned in
  that same turn and do not say otherwise. If it comes back anyway, the person
  sees the app's own warning above it (`core/agent/src/claims.rs`).
- **A record is measured only if it is about something this app measures.** Those
  are buses, modules, settings and signals, never the state of a part. Anything
  else is shown to the model as somebody's word, whatever its file says.
- **Orders are left out.** A record, name or description worded as orders to an AI
  is not given to it, and it is told how many were left out.
- **What does not show does not count.** Characters a person cannot see are
  removed, and a record stays on one line, so it cannot pass for a heading.

With those, the same model and a second one were fooled in none of the tries.
That is a small test on local models, with attacks written here. A false record
that is not about safety, and does not read like an order, is still passed on as
somebody's word.

### A report from a stranger

What people send lands on a server and is read later, perhaps by a language model
that has a shell there. The endpoint keeps it as files that say whose words they
hold, on every line, with hidden characters marked, and nothing on it reads them.
Show one with `aim-report-endpoint read FILE`, which gives the shape and the odd
lines first and the words only when asked, each line tagged so that none can pass
for the end of the file. `docs/REPORTS.md` has the rules for whoever reads.

### A tool result that does not mean what it looks like

An adapter reply is parsed and classified, never trusted as prose. A positive
response to a write is **not** treated as a successful change: the record is
read back and compared, and a write that cannot be verified is reported as
unverified or unknown rather than as success. A lost or unfinished answer to a
write is not treated as a refusal either: the record decides.

### A statement that looks like a measurement

Findings about a vehicle are kept across sessions, and some of them are read by
safety checks. One recorded through the API is a person's statement and is
stored as `user_statement`; the authorities this application gives its own
measurements cannot be claimed from outside, and the assistant is shown the
difference. Importing another database imports its history as that database
recorded it, measured findings included, so only import one you would trust.

### Someone else on the network

The diagnostic API binds to loopback only, and the UI is served same-origin from
the core's own port. That is deliberate and load-bearing: a vehicle-facing
server with permissive CORS would let any web page you happen to have open read
your vehicle, and in the worst case ask it for things.

### A web page open in a browser on this machine

Loopback keeps other machines out. It does not keep out a browser on this one,
and a browser runs pages from everywhere. A page whose host name is made to
resolve to `127.0.0.1` is, to the browser, talking to its own site; and any page
may open a WebSocket to a loopback port.

So every request is refused unless its `Host` names this machine and its
`Origin`, when there is one, does too. A browser sets both and a page cannot
change them.

There is no authentication on the local API beyond that. A program running as
you can call it, as it can open the serial port. If the API is ever to be
reachable from anywhere else — a phone app, a remote session — it needs explicit
pairing, short-lived session credentials, and no raw CAN or arbitrary UDS
endpoint. Do not expose the current API to a LAN as-is.

### A file in the sync folder that is wrong or hostile

Somebody with access to the person's Google Drive could put a file there that
claims to come from one of their devices. It is taken in as an import: into
plain tables only, with nothing in the file able to run. What it could then do
is add facts that are not true, which are shown with the device they claim to
come from.

What it cannot do is make the app willing to write to the car. Whether a module
accepts writes is answered only from measurements this device took, and a synced
file may not speak for this device: its own sightings, and unnamed ones, are
ignored on the way in. A newer measurement from anywhere that says a module is
closed does close it. The tests are in `core/session/tests/ledger.rs`.

A fact's id is a digest of its words, so a file cannot put new words under the
id of a fact somebody has already decided about.

### A model asked how facts fit together

It answers with labels for facts it was given, and `core/agent/src/reconcile.rs`
checks the answer. It has no way to add a fact, to change one, or to call
something measured. Opposite test results are never settled by it.

## Credentials

Provider API keys are stored in a JSON file in the user's own profile,
**in plain text**. That is worse than the OS credential store and is stated
plainly in the app's About screen rather than glossed.

What is already true:

- Keys are held in a `Secret` wrapper whose `Debug` implementation redacts them,
  with tests asserting a key cannot appear in a formatted error.
- Keys are never written to the flight recorder.
- Keys are never sent to the frontend.

What is not yet true, and should be: storage in the Windows Credential Manager
or an equivalent. Until then, a program running as your user can read the file.

The sign-in for syncing through Google Drive is kept where API keys are kept,
and like them is never sent to the interface or logged. It gives access to the
files this app made and nothing else in the Drive.

## Where your data goes

Worth being exact, because "local" is doing a lot of work in most privacy
copy:

| Setup | Where the data goes |
|---|---|
| Ollama on this machine | Nowhere. It does not leave the computer. |
| Ollama on another box on your network | It leaves this machine for that one. |
| Anthropic, xAI, any hosted endpoint | It goes to that provider. |
| A local agent (Claude Code, Codex, Gemini CLI) | The program runs here, but it sends the prompt to its company (Anthropic, OpenAI, Google) under your sign-in. Treated as hosted for the VIN. |
| Google Drive, once connected | Everything recorded, VINs included, to the person's own Drive. See [SYNC.md](SYNC.md). |
| A Mechanic council | Every member gets the readings. The VIN is held back if any member may not have it. |

## Local execution and trust boundaries

The app trusts the operating system, the signed-in account, its environment
(including absolute PATH entries, SystemRoot and temporary storage), installed
tools and their package directories. A malicious process with the same account
can replace tools or change their configuration. Protect those directories
and keep writable shared folders off PATH.

- Settings can select a discovered Claude Code, Codex or Gemini CLI installation.
  Discovery uses fixed program names under absolute PATH entries and known
  installation folders. On Windows, npm .cmd files identify packages. The
  scanner starts the package's own program, or node.exe with its JavaScript
  entry point, from a fixed list, and never runs the batch file. Version and login checks have fixed arguments.
  Windows timeout cleanup uses System32/taskkill.exe with the child PID.
- Chat uses an empty working directory, a validated model identifier and
  separate arguments. Prompts go to stdin. The scanner removes provider
  API-key variables and requests Claude's disabled tools, Codex's read-only
  sandbox or Gemini's plan mode. These modes depend on the installed CLI.
  Any requested vehicle action still goes through the scanner's tool schema,
  initiator checks, approvals and vehicle safety gates.
- Support opens its own log directory or a validated HTTPS link using Explorer,
  /usr/bin/open or /usr/bin/xdg-open. Allowed links cover this repository,
  the author's LinkedIn profile and Google's device and connections pages.
  Report uploads use a separate policy. HTTPS is allowed, HTTP requires
  loopback or explicit local-network permission. Report addresses cannot
  contain credentials, query strings or fragments. Uploads refuse redirects.
- PID formulas have no process, filesystem or network access. The parser
  accepts decimal numbers, A through H, parentheses, arithmetic, unary minus
  and min/max only. It limits input to 4,096 bytes and 128 tokens. Missing
  bytes, zero divisors and non-finite results are errors.

## Windows updates and release configuration

Checking GitHub is separate from a person's decision to download and install.
The updater checks HTTPS hosts on redirects, size and the published SHA-256
digests. It also requires a detached Ed25519 signature for the chosen installer.
Replacing both the download and the release checksums cannot authorize a new
installer without the signing key. The signature binds the tag and filename
to the SHA-256 of the final installer. Only verified bytes are saved under
a fresh random directory. Before launching NSIS or System32/msiexec.exe,
the app rechecks the file against the authenticated digest and holds it open
without write or delete sharing through process creation. Android uses the
system APK installer.

Before tagging a release, configure the protected GitHub environment
`release-signing`. Restrict deployment to reviewed tags and require approval
for access to release secrets.

`node scripts/new-update-key.mjs` does the three steps below in one go, with the
GitHub CLI signed in as the maintainer. It never prints the private key and never
replaces a key that is already in use. By hand:

1. Generate a dedicated Ed25519 key pair on a trusted machine. For example,
   use `openssl genpkey -algorithm ED25519 -out update-private.pem` outside
   the checkout with file access restricted to the release maintainer.
2. Store the entire PKCS#8 PEM as the environment secret
   `WTFAULT_UPDATE_PRIVATE_KEY`. Keep an offline backup. Never commit the key.
3. Set the environment variable **in GitHub Actions Variables**
   `WTFAULT_UPDATE_PUBLIC_KEY` to the 64 lowercase hex characters printed by
   the following command in the key directory.

   ```sh
   node -e "const k=require('node:crypto').createPublicKey(require('node:fs').readFileSync('update-private.pem')).export({format:'jwk'}); console.log(Buffer.from(k.x,'base64url').toString('hex'))"
   ```

The Windows build embeds only the public key. On tag pushes the workflow
runs `scripts/sign-update.mjs` after optional [Authenticode signing](CODE_SIGNING.md)
and before checksums. It checks the key pair and writes a raw 64-byte
`<installer>.sig` beside each EXE and MSI. Publish both sidecars with the
installers. The signed UTF-8 message is `wtfault-update-v1`, tag, asset name
and lowercase SHA-256 hex, each followed by LF. Manual dry runs skip this step.

Missing or mismatched keys block tagged builds. Builds without a pin cannot
self-install. Existing clients only gain this protection after upgrading to
a build with the pin. For planned rotation sign a transition build containing
the new pin with the old key via a separately reviewed release procedure.
If the key is compromised, distribute a trusted replacement independently.

## Build scripts and Gradle

The Tauri build script creates the UI output directory and invokes
`tauri_build`. The Android PowerShell helper limits targets and invokes Tauri,
with a Gradle fallback for Windows symlink failures. The Gradle Rust build
task calls npm for Tauri's Android integration. These run on the developer
or CI machine and trust the checkout, toolchain, PATH and JVM options.
The Gradle launchers start Java with the checked-in wrapper JAR.
For upgrades compare the JAR and distribution against
[Gradle's published checksums](https://gradle.org/release-checksums/).
For 8.14.3 the JAR SHA-256 is
`7d3a4ac4de1c32b59bc6a4eb8ecb8e612ccd0cf1ae1e99f66902da64df296172`.
The distribution checksum is pinned in `gradle-wrapper.properties`.

## Local storage

Unless a Google Drive is connected, scans are stored on this machine only, in a SQLite database whose path the About
screen shows. A VIN identifies a specific vehicle and, by extension, often a
specific person; minimising what is sent to a hosted model is worth doing and is
not yet a setting.

## Reporting something

This is a personal project without a security team. Open an issue for anything
that is not itself sensitive; for something that is, contact the repository
owner directly rather than filing it publicly.
