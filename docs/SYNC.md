# Keeping your devices in step

A car is scanned by whichever device is at it. Sync makes the phone and the
desktop know the same about every car, through a folder in **your own Google
Drive**. It is optional and off until you connect. There is no WTFault account
and no WTFault server.

## Using it

1. *Settings* → *Your devices* → **Connect Google Drive**.
2. Copy the code, open the Google page, enter the code, tick the box for the
   WTFault files and allow it.
3. Do the same on the other device, with the same Google account.

After that it runs by itself: shortly after the app opens, every 15 minutes
while it is open, and after you disconnect from a car. It never starts by itself
while a car is connected. On a phone, recordings wait for a connection that is
not metered; what was learned is small and goes at once.

**Disconnect this device** forgets the sign-in on that device only. To end
access for all of them, use Google's
[connections page](https://myaccount.google.com/connections). (Google's own
"revoke" ends every device at once, which is why the app does not call it.)

## What is sent

Everything the app has recorded: what it learned about each car, checkups, the
names and dashboards you gave them, as-built files, NHTSA look-ups, your chats
with your mechanic (without their photos), and every recorded scan and drive. **VINs are included.** Google stores it as it stores
any file of yours; it is encrypted on the way, and not encrypted from Google.

Never sent: API keys, provider settings, the report address, this sign-in.

The folder is called **WTFault** and is yours to look in, copy or delete.
Deleting it deletes nothing from the app: the next sync fills it again.

| File | What it holds |
|---|---|
| `knowledge-<device>.sqlite.gz` | All that one device knows that is not a recording. Only that device writes it |
| `session-<id>-<events>.sqlite.gz` | One recorded session |

Each is an ordinary WTFault database, compressed. *Import database* reads them
once unpacked.

A chat goes on from either device. One you delete is deleted on the others too,
the next time they sync.

**Keep every device up to date.** An older app cannot read what a newer one
sends. It says which file it left out, and reads it once it is updated.

## How facts are merged

**No fact is lost.** Each is kept with when and on which device it was seen. A
merge only decides which is shown first.

1. **Rules settle what is plain.** The same words are one fact. The newest
   measurement of something that changes, like a computer's software, is how it
   is now. A scan that reached everything another did and more is the fuller
   one, even if it is older. Something typed in never replaces a measurement.
2. **The AI model you set up looks at the rest.** It is given the facts and
   their dates, without the VIN, and says how they fit together: the same, it
   changed, one is fuller, or both hold. It cannot add, edit or delete a fact.
   Its answer is checked and thrown away if it leaves a fact out, puts a note
   ahead of a measurement, or makes up a condition no fact mentions. With no
   model set up, the facts stay side by side.
3. **You settle real contradictions.** "Works" and "does nothing" are never
   decided for you. They show in the Garage, with the AI's pick marked.

Every decision has its reason, and *Garage* → *What it taught* undoes it. What
you decide on one device holds on all of them.

**Changing the car does not depend on any of this.** Whether a module accepts
writes counts only when *this* device measured it. A synced file can show that
another device found it open, and never opens it here.

## Setting up the Google side

Needed once, by whoever builds the app. A build without it says so, and takes
your own client in *Settings* → *Your devices* → *Add a Google client*.

In [Google Cloud](https://console.cloud.google.com), signed in to any account:

1. **Create a project**, for example "WTFault".
2. **Turn on the Google Drive API**: *APIs & Services* → *Library* → *Google
   Drive API* → *Enable*.
3. **Fill in the consent screen**: *Google Auth Platform* → *Branding*: the
   app's name and an email address. *Audience*: **External**.
4. **Add the scope**: *Data access* → *Add or remove scopes* →
   `https://www.googleapis.com/auth/drive.file`. Google classes it as
   non-sensitive.
5. **Publish it**: *Audience* → *Publish app*, so its status is **In
   production**. Left in *Testing*, every sign-in stops working after seven
   days.
6. **Create the client**: *Clients* → *Create client* → type **TVs and Limited
   Input devices**. Copy the client ID and the client secret.

Then either type both into the app on **each** device, or build them in:

- **Releases:** in the GitHub repository, *Settings* → *Secrets and variables* →
  *Actions*, set the variable `AIM_GOOGLE_CLIENT_ID` and the secret
  `AIM_GOOGLE_CLIENT_SECRET`. The ID works saved as a secret too.
- **A build of your own:** set the environment variables of the same names when
  building, or when starting the app.

**Every device has to use the same client.** Drive appears to show an app's
files only to the client that made them, so two clients would be two separate
folders that never meet.

The client secret of an installed app is not a secret, and Google's own guide
says such apps cannot keep one. Nothing depends on it. What gives access to a
Drive is the sign-in, which stays on the device: in the operating system's
credential store on a desktop, and in the app's private storage on Android.

## Trying it without Google

```powershell
cargo run -p aim-sync --features fake-google --example fake_google
```

starts a stand-in on `127.0.0.1:8799` that keeps nothing. Start two copies of
the app with separate `--db` and `--settings`, and these set:

| Variable | Value |
|---|---|
| `AIM_GOOGLE_ENDPOINT` | `http://127.0.0.1:8799` (only an address on this machine is accepted) |
| `AIM_GOOGLE_CLIENT_ID` | `fake-client` |
| `AIM_GOOGLE_CLIENT_SECRET` | `fake-secret` |
| `AIM_KEYS_IN_FILE` | `1`, to keep the pretend sign-in out of your credential store |

## Checked against Google

On 2026-12-23, with one client built into both apps: an Android phone signed in
and sent what it knew and 8 recordings. A Windows PC signed in to the same
account and received all 8, each with the same number of events, readings and
codes. So one client's files are visible to that client on another device.

## Not checked yet

- **Two devices that disagree**, through Google. Settling facts has only been
  run against the stand-in.
- **That a sign-in lasts.** It should, with the client *In production*.
