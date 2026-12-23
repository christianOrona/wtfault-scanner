# Problem reports, and what else the app can send

The app can assemble a problem report: its version, the operating system, how
the last run ended and the end of its log. A person can copy it, save it, or,
in a build that has a report address, press **Send** (#50).

## What Send does

- It posts the text **exactly as shown on screen**, with the app's version and
  the operating system, and nothing else.
- Identifiers are withheld by default, before the text is shown: every VIN the
  app has recorded and anything else shaped like a VIN with a valid check digit
  is reduced to its manufacturer and model year, and the user name and home
  folder are taken out of file paths. The screen says what was taken out, and
  the person can turn it off.
- It is never automatic. There is no setting that sends reports for you.
- If the address cannot be reached, the report can still be copied or saved,
  exactly as before.

## Sharing what a vehicle taught

The same Send carries a **contribution** (#51): what was measured on the
connected vehicle, ruled out first, then established, then observed (which is
how a module map is made). It names the vehicle by make, model and model year;
the VIN is never included, and the text goes through the same withholding.
`GET /api/v1/vehicles/contribution` assembles it and sends nothing.

## Sending a session

A session can be sent whole, as its **replay transcript**: every command the
app sent the adapter and every line it answered, in order. *Sessions* → a
session → *Send transcript*, beside *Export transcript*, which saves the same
text to a file for reading first.

This is the one structured thing the app sends, because the rest is made
from it. A scan, a recorded drive, the module map and whatever was read from
a module, as-built blocks included, are all in the transcript, and replaying
it without the vehicle produces them again. It is how the recordings under
`core/diagnostics/tests/replays` became tests.

- The VIN is always replaced before it leaves: the manufacturer, model year
  and plant stay, the serial becomes zeros, as text and in the bytes the
  vehicle sent it in. There is no way to send the real one.
- If any VIN this app has recorded can still be found in the text, nothing
  is sent and the answer says what was found.
- Module serial numbers and part numbers stay, as they do in an exported
  transcript. They describe a module, and are what makes a module map.
- At most 8 MiB. A first scan of a real vehicle is about a quarter of one.

An as-built **file** imported from the manufacturer is not sent. It is one
person's record from a service they signed in to, and it is never shared
(`docs/KNOWLEDGE-ENGINE.md`).

`POST /api/v1/sessions/{id}/transcript/send` sends it.

## Giving the app an address

Sending is optional, and off until the app has somewhere to send to. With no
address there are no Send buttons, and nothing leaves except as a file the
person saves.

The address is a setting: *Settings* → *Sending what you share*. Type the
address of a report endpoint and save it; *Remove* takes it away again. It is
kept in the settings file, and it is the address every Send uses from then
on.

Only `https://` addresses are accepted, apart from `http://127.0.0.1` and
`http://localhost`. A name typed without `https://` is taken to mean it.

### An endpoint on your own network

An endpoint on a computer of yours usually has no certificate, so it cannot
be reached over HTTPS. *Allow an address on my own network without HTTPS*,
under the address box, accepts plain `http://` for it: a private address such
as `http://192.168.1.50:8790`, or a name ending in `.local`, `.lan` or
`.home`. It is off unless you turn it on, for two reasons the screen also
gives:

- A report sent this way is **not encrypted**. Anybody on that network could
  read it.
- It only arrives while the device is on that network. Away from it, Send
  fails and the report can still be copied or saved.

Plain HTTP to anywhere else is refused whether or not this is on.

A build can also come with an address, for a project that hosts an endpoint
for everybody:

```sh
AIM_REPORT_ENDPOINT=https://reports.example.org cargo build --release -p aim-api
```

The same variable set when the app starts overrides the one it was built
with, which is how a test points the app elsewhere. An address saved in
Settings is used before either, and the settings screen says which one is in
use.

## Running the endpoint

`apps/report-endpoint` is the receiving end. It needs no database:

```sh
cargo run --release -p aim-report-endpoint -- --dir /var/lib/wtfault-reports --port 8790
```

Put it behind a proxy that terminates TLS, and pass `--trust-forwarded-for`
only then. What it promises:

| | |
|---|---|
| Body | At most 256 KiB of report text, or 8 MiB of transcript. Larger is refused before it is parsed. |
| Rate | 5 uploads per address per hour, and 1,000 per day and 1 GiB per day across everybody (`--per-address`, `--per-day`, `--per-day-megabytes`). |
| Storage | One file per upload under a folder per day: a report as `.txt` with its version, platform and time of arrival, a transcript as `.transcript` with those in a note on its first line, so it replays as it stands. The sender's address is held in memory for the rate limit only. |
| Input | A report is `version`, `platform` and `text`; a transcript is `version`, `platform` and `transcript`, and every line of it must be a `#` note, a `>` command or a `<` reply. Anything else is refused. Nothing received is executed, fetched or used as a path. |

`GET /v1/health` answers `ok`. Reports arrive at `POST /v1/reports` and
transcripts at `POST /v1/transcripts`.
