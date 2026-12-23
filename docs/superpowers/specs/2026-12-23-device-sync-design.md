# Sync between devices, and merging what they know

Status: approved in outline by the owner on 2026-12-23. The Google Cloud client
is set up separately (see `docs/SYNC.md`); everything else is built without it.

## Why

A car is scanned by whichever device is at it. The phone and the desktop each
know things the other does not, and the only way to join them is to export a
database file by hand and import it on the other side.

## Goals

- Either device ends up with everything the other has: what was learned about
  each car, checkups, names, dashboards, as-built files, and every recorded
  drive and scan.
- No account is needed to use the app. Sync is off until a person turns it on.
- **No fact is ever lost to a merge.** Facts are kept; what changes is which
  one is shown first.
- Clear merges apply by themselves. A person is asked only about a real
  contradiction.

## Not goals

- Sharing between different people, a WTFault server, or a WTFault account.
- Syncing API keys, provider settings or the report address.
- Joining facts filed under different subjects. The reconciler compares facts
  about the same subject on the same car.

## Approaches considered

**Where the data goes**

| | Trade-off |
|---|---|
| A folder in the person's own Google Drive *(chosen)* | One sign-in, no server, works from anywhere. Needs a Google Cloud client |
| A server on the owner's home machine | Full control, but helps nobody else and has to be kept running and secured |
| A plain folder kept in step by Drive's desktop app | No sign-in on a PC, but Android offers no equivalent for a folder |

**How facts are merged**

| | Trade-off |
|---|---|
| Rules only | Predictable, but cannot tell "it changed" from "one of these is wrong" |
| A model rewrites everything into one summary | Reads well, and quietly loses or invents facts |
| Keep every fact; rules first, a model proposes, code checks *(chosen)* | More to build. Nothing is lost and every step can be undone |

## Facts are kept in a ledger

`vehicle_knowledge` held one row per car and subject, so a newer finding erased
the older one, on one device as well as across two. It is replaced by:

- **`knowledge_facts`**: one row per distinct fact. Its id is a SHA-256 of the
  VIN, subject, outcome, claim, evidence and authority, so the same fact found
  on two devices is one row without anybody comparing them.
- **`knowledge_sightings`**: for each fact and device, when it was first and
  last seen, and in which session. Merging takes the earliest first and the
  latest last, so the order things arrive in does not matter.
- **`knowledge_decisions`**: an append-only log of what was decided about facts:
  by the model or by a person, with the reason. Undoing is another entry.

What is *shown* is worked out from those three by a pure function, so two
devices holding the same rows show the same thing.

### Rules, applied first

1. Hidden facts are not shown, and can be brought back.
2. Facts with the same outcome and the same words are one fact.
3. A subject the app itself measures and that is simply a current state
   (calibration, identity, protocol, what was written) shows the newest
   measurement; earlier ones are its history.
4. A typed note never replaces a measurement. It is shown beside it, marked.
5. Anything else with more than one fact is **open**: all of them stay visible
   until it is reconciled.

### The model reconciles what is open

It is given the open facts, their evidence, dates and devices, without the VIN,
and answers with one action per group: `same`, `changed`, `fuller`, `both`,
`contradiction` or `unsure`. Code accepts an answer only when it:

- names facts that exist in that group, and accounts for each exactly once;
- gives a reason;
- does not call opposite outcomes the same fact;
- does not put a typed note ahead of a measurement;
- does not call something superseded by an older sighting.

A rejected answer changes nothing: the facts stay open. `contradiction` is put
to the person, who picks one, says both are true, or leaves it. `unsure` leaves
all of them visible and is not asked again until a new fact arrives.

A decision covers the facts it was made about. A new fact on the subject opens
it again.

### Safety

Whether a module takes writes is read from the ledger directly: the newest
measurement **made on this device**, whatever any decision says. A fact that
arrived by sync is shown and never unlocks a change. The cost is one probe per
device; the alternative is a file in a cloud folder being able to open a gate.

## Sync

A visible folder, **WTFault**, in the person's Drive, holding WTFault databases:

- `knowledge-<device>.sqlite.gz`: everything a device knows that is not a
  recording. Each device writes only its own, so two devices never overwrite
  each other.
- `session-<id>-<events>.sqlite.gz`: one recorded session. The name says how
  much is in it, so a session that was finished later is a new file.

Bringing one in is the existing database import, which already promises that
nothing is replaced by something older and that importing twice adds nothing.

Three things the import could not carry, because it was built for a one-off
copy, and which a repeated sync would undo:

- a rename: names now carry the time they were given, and the newest wins;
- "that visit was my truck": the merge is recorded, so the empty car does not
  come back;
- a removed as-built file or VIN look-up: recorded as removed, and only a newer
  import brings it back.

**When:** shortly after the app opens, every 15 minutes while it is open, after
an adapter is disconnected, and on **Sync now**. Never by itself while an
adapter is connected. Recordings wait for an unmetered connection on a phone
unless the person allows mobile data; what was learned does not wait.

## Signing in

Google's sign-in for devices: the app shows a short code, the person enters it
at google.com/device, and the app is given access. Chosen because Drive appears
to show an app's files only to the OAuth client that made them, so both
platforms have to use one client, and this flow is the one that works the same
way on both. It allows the scope used here, `drive.file`: only files this app
made or was given.

The client comes from, in order: Settings, the environment, or the build
(`AIM_GOOGLE_CLIENT_ID`, `AIM_GOOGLE_CLIENT_SECRET`). With none, the screen says
sync is not set up in this build.

The refresh token is kept where API keys are kept. **Disconnect** forgets it on
this device. It does not revoke it, because Google's revocation signs out every
device at once; the screen links to the Google page that does that.

## What a person is told before connecting

That everything goes to their own Google Drive, VINs included, that Google
stores it, that API keys are not sent, and what is excluded on mobile data.
