# Status

Where the project actually is, updated when something significant changes.
Not a changelog — see `CHANGELOG.md` for releases — and not a diary.

Last reviewed: **2026-12-23**

---

## Verified on real hardware

Evidence, not intention. Everything here has run against a vehicle.

| | |
|---|---|
| Vehicles seen | 5 real (2019 F-250 ×2, 2012 F-250, 2023 Honda Odyssey, 2016 Mazda3), plus three virtual ones: the truck, a 29-bit petrol Honda, and a 2004 Toyota on the K-line |
| Adapters | FTDI USB at 500000 baud, Bluetooth ELM327 clone at 38400, OBDLink MX+ (STN) |
| Phones | Pixel 9 (Android 17) over Bluetooth to the STN adapter: one 71-minute drive and one checkup in the 2019 F-250 |
| Sessions recorded | 44 on a real adapter |
| Adapter exchanges logged | ~74,400 |

OBD-II services 01–0A, UDS 0x10/0x19/0x22/0x2E/0x3E, full-bus module sweep,
Mode 06, readiness, live data, session comparison, flight recorder.

UDS 0x27 is sent in one form only: a seed request, to learn whether a module
has security access at all. No key is ever sent, and nothing here unlocks a
module.

A guided procedure reached its measured state on a real engine for the first
time on 2026-09-11: `warm_idle` went `waiting` → `holding` → `measured` at 86 °C
coolant and 600 rpm. It also proved the procedure was measuring nothing it
existed for — see below.

**A setting was changed on a real vehicle and the vehicle behaved differently,
for the first time, on 2026-09-13.** "Turn off the double honk after I leave the
cabin": `DE28` byte 6 on the body control module at `72E`, `01` → `00`, written,
read back, ignition cycled, and the owner confirmed the horn no longer chirps.
The confirmation is the claim, not the read-back — this project has already
measured a case where four bytes read back correctly and nothing moved.

## Findings from real sessions

Mined from the local session database. These are measured counts, not guesses.

### The first inspection on a real OpenRouter model, on a real truck

The 2019 F-250, from the phone, 2026-12-21. It finished and was wrong in ways
that were this build's doing. Its one active fault, C1001-78 from the module at
7B1, was called a serious chassis fault. That module's part number (19H423) and
public address lists make it the parking camera module, and failure type 78 is
"alignment or adjustment incorrect": a camera to calibrate. The raw reply was
the same on 2026-12-18 (status 0x0B: failing, confirmed, no warning lamp).

**Fixed; not yet re-run on the truck.** Four causes, each with a test:

- Every code from the full scan was refused as invented, because only
  `read_dtcs` was collected and `C1001-78` was compared whole with `C1001`. The
  run used all 14 steps and its last draft was accepted unchecked.
- The module had no name and the failure type no meaning.
- The emissions monitors were described with petrol names on a diesel, and the
  report said the oxygen sensors were healthy. Mode 01 PID 41 (this drive
  cycle) still has petrol names: its reply does not say the engine type.
- The copied report was headed "Pre-purchase inspection" for an owner.

Failure type meanings come from two public lists that agree, not from the
standard itself, which is not free to read.

### A phone drive lost half its readings to Android's app freezer

A 71-minute drive in the 2019 F-250 on 2026-12-16, live data on a Pixel 9 over
Bluetooth (an STN adapter: it answers `STPX`), six signals from the ECM at 7E8.
13,898 readings were recorded, every one the phone showed, none negative and
none out of order. But the stream stopped three times, for 2, 21 and 15
minutes, 38 minutes in all. Each stop began 20 to 70 seconds after the app left
the screen and ended the second it came back, matched against Android's own
usage log; the request in flight at the time reported `elapsed_ms` of up to
1,253,815. The adapter dropped the Bluetooth link during the two long ones and
the core reconnected each time.

**Fixed.** The app now runs a foreground service, with a notification, while
an adapter is linked, so Android cannot freeze it. A link the adapter drops
keeps the service for 90 seconds, because the reconnect usually happens with
the app off screen and Android refuses to start the service from there.
Not yet measured on a drive.

Also measured, as a baseline for this truck: coolant held 84–91 °C (mean
86.6), intake air 13–42 °C, manifold pressure 94–245 kPa absolute (96 at
idle), up to 2,936 rpm and 126 km/h, mean load 25%. No codes; warm-ups since
cleared reads 255, the counter's ceiling. One request for six PIDs took about
1.7 s, each PID answered alone in 120–360 ms.

The phone showed negative numbers when slowing down, which no reading was.
The trend chart padded its axis 12% past the readings, so a speed chart
ending at 0 labelled its bottom about −15, and a truck standing still got an
axis of −1 to 1. **Fixed**: a reading that never goes below zero gets an axis
that starts at zero at the lowest.

### The first vehicle that is not a Ford

A 2023 Honda Odyssey, 3.5 L petrol, through the OBDLink MX+ on 2026-10-04: one
session, 13,885 exchanges, now a CI replay. It connected on 29-bit CAN at
500 kbit/s with no bus error on the main bus, identified from its VIN, and a
full scan found 13 modules with no fault that had a fault bit set. Self-test
results were read from the engine. What it showed that the truck could not:

- **Nothing is on its second-bus pins, and the scans asked every address
  there anyway.** Listening heard nothing at 500, 250 or 125 kbit/s, and every
  request then came back `CAN ERROR`: 3,738 of them across one module scan and
  three full scans, about a minute of each full scan. **Fixed** in the simulator
  it now reproduces exactly (534 per module scan); a sweep stops after three in
  a row. Not yet re-run on the vehicle.
- **Its engine has no PID 05.** It lists 59 service 01 PIDs, and coolant
  temperature, intake air temperature and air flow are only on 67, 68 and 66.
  This build decoded none of them, so the car had no coolant temperature at
  all and *Warm idle* could never see a warm engine. **Fixed, in the
  simulator**: whatever asks for one of the three older readings is given the
  newer PID on an engine that lists that and not the older one, and the
  simulated Odyssey now lacks 05, 0F and 10 as the real one does. Decoders for
  66, 67, 68 and A6 (odometer) are unverified. Its recorded replies decode to
  87 and 57 degC on two coolant sensors with the gauge at about half, 60 degC
  intake air and 4.75 g/s of air: plausible, and checked against nothing else
  the car said.
- **Its recorded odometer reply is ten miles from the dash.** `00 06 B0 1C`
  decodes to 43,830.0 km, which is 27,234.7 miles; the owner read 27,224.
  Either the layout is right and one digit was misread, or it is wrong by
  0.04 %. Not settled, and PID A6 stays unverified.
- **Ten more of its PIDs are decoded, none of them read yet.** Wide-range
  oxygen sensor voltage and lambda (24, 28), fuel tank vapour pressure (32),
  secondary oxygen sensor trims (55-58), engine friction (8E) and the two PID
  lists above 80. Its first session asked for none of them, so nothing recorded
  checks them. Five have no decoder: 13, 6C, 9D, 9E and 9F. PID 41 has been
  decoded since, and has not been read either.
- **Every module refused every standard identification identifier**
  (`7F 22 31` to F187, F188, F18A, F191, F195, F197 and Ford's two), so 11 of
  13 are still listed by address. The engine and transmission name themselves
  and report a calibration identification through service 09.
  **Built, not yet seen on a car** (#15): Hondas report a part number at F181,
  which that visit never asked. It is now asked on a Honda, and
  `vehicle-profiles/honda/modules.yaml` names a module by its base, from
  openpilot's public Odyssey part numbers at the addresses this car answered
  on. Adding it showed the module-name model was Ford-shaped: Ford's
  identifiers, part-number shape and make were in the code. They are data now,
  and Honda added no Honda code. The recording replayed with F181 replies
  added names five more modules; one (18DAF128) never reaches F181, because
  its first identification request got no answer at all.
- **Those calibration identifications were read and kept nowhere.** **Fixed**:
  the software identity read stores them on the module.
- **One module's fault list was cut off** at 97 of 163 bytes, twice: it
  answers "pending" first and the full scan stopped listening at 1.17 s.
  **Fixed, unverified**: it is given 2.5 s.
- **The Full scan screen lost a finished scan** when another tab was opened,
  and the readiness card blamed the vehicle for being asked before the first
  scan. Both **fixed**.
- **Its recording could not be exported.** The VIN anonymiser did not read a
  29-bit address printed as four bytes, left the VIN in place, and the export
  refused, as designed. **Fixed.**

The owner read 27,224 on the odometer that day, which is what PID A6 will be
checked against.

### A Mazda, and its as-built file

A 2016 Mazda3 through the OBDLink MX+ on 2026-12-11: two sessions, about
4,950 exchanges. The main bus is 11-bit CAN at 500 kbit/s with 15 modules; the
second, on pins 3 and 11, runs at 125 kbit/s with four. The VIN decodes as
"Mazda (Japan)", 2016, with no model.

- **Its body modules answer Ford's own identifiers.** 720, 726, 731, 737 and
  7B7 refused the standard names (F187, F18A, F195, F197) and gave part
  numbers through F111, F113 and F188, as the F-250 does. 726 also answered
  F191.
- **Its as-built file is Ford's format**, lines labelled like `726-01-01`
  with a closing checksum byte, for the same five modules, and all five were
  awake on the bus. The import refused it because it allowed Ford's marques
  only. **Fixed**: Mazda files are accepted.
- **Whether its blocks follow Ford's numbering is not measured.** Nothing read
  `DE00`-`DEFF` on those modules, so block N ↔ `0xDE00 + (N - 1)` is
  still Ford-only evidence, and the app says so on a Mazda until a comparison
  against the live modules settles it.
- 7F1 refused to report its faults.

### Self-tests were shown under the wrong names

Found at a desk on 2026-10-12, from the Odyssey's recording. Its engine reports
self-test results at 01, 02, 05, 06, 21, 22, 31, 35, 36, 3A, 3C, 3D, 81, 82
and A2 to A7: a petrol V6's oxygen sensors, catalysts, valve timing, vapour
leak checks, fuel system and six cylinders. The table this build shipped
called 3A valve timing, 3D a filler-cap leak check, 81 and 82 NOx
aftertreatment, and had no name for 35 or 36. It had been wrong from 39
upward since the first commit, and the simulator had been written to match it.

**Fixed.** The names follow SAE J1979 as python-OBD lists them, which is what
the Odyssey's own set of ids fits. Pass, fail and margin never used the name
and were not affected. Not looked at on a vehicle since.

### Certain PIDs time out repeatedly and we keep asking

`0121`, `011C` and `011F` each hit the 6-second request ceiling, across ~1,350
requests. A PID that has timed out several times in a session is not going to
start answering, and each retry costs six seconds of a person's time.

**Fixed.** A parameter that times out three times running on a module stops
being asked for the rest of the session. Reported as "stopped being asked",
not as unsupported: a timeout is not a negative response and the vehicle never
said no.

### A real code with no catalogue entry

`P0269` was read from a vehicle — confirmed, pending and permanent — and has no
description. The structural decoding is shown and no description is invented,
which is the designed behaviour, but this is a generic SAE code that belongs in
the shipped catalogue.

**Fixed.** The whole cylinder contribution/balance range is catalogued, not
just the code that was reported - the next one to turn up will be its
neighbour.

### Adapter-level failures are more common than expected

Across all sessions: `stopped` 611, `not_understood` 264, `timeout` 345,
`bus_error` 73, `unable_to_connect` 12. `stopped` in particular is high enough
to be worth understanding rather than absorbing.

**Not seen in the latest session.** The `STOPPED` replies were traced to the
address sweep sending the next header while the adapter was still listening
for the last probe, and the adapter now resends the command it never got. The
2026-09-28 full scan of the same truck, now a CI replay fixture, has 326
header changes and no `STOPPED` at all, no bus errors, one `?` (the
multi-PID request a v1.4b clone does not support) and two `BUFFER FULL`.
Whether the resend or the bus-selection fix ended them cannot be told apart
from one session.

Counted again on 2026-10-04 from the session database, which does record
timeouts: across every session on a real adapter, `stopped` 1,921, `timeout`
1,657, `not_understood` 258, `bus_error` 141, `unable_to_connect` 19. Every
`stopped` and every `timeout` is from 2026-09-13 or earlier. The 2026-09-28
visit was five sessions and 12,794 replies with neither.

### Protocol detection accepted a failed bus init

Fixed. On a CAN-only vehicle the app settled on ISO 9141-2 because
`BUS INIT: ...ERROR` classified as informational, and informational counted as
success. The classifier now treats a failed bus init as a bus error, and the
protocol sweep requires actual data before declaring a protocol found.

### Session database reported as malformed

Fixed, and it was never corrupt. A healthy database paired with a write-ahead
log belonging to a different database produces exactly that error; the
mechanism was reproduced deliberately. The failure message now names the file
and says the history is probably not lost.

### UDS fault reads returned hundreds of records that were not faults

Every `59 02` reply recorded from a 2019 F-250 across four sessions — about
4,000 records, ~480 per full scan — had status `0x40` or `0x50`: self-test not
completed. None had a failing, pending or confirmed bit. The full scan counted
them as faults and the per-module read called them pending. A 2012 F-250
returned 543 records, of which 5 had fault bits set.

**Fixed.** Only records with one of the low four status bits set are listed,
counted or stored; the rest are counted in a `uds_codes_not_faults` note.
Re-run on the 2019 F-250 on 2026-09-28: 725 records set aside, 8 real faults
in 6 modules.

### A full scan after a module scan found nothing

Measured 2026-09-28 on the 2019 F-250. The module scan went back to the
primary bus with `ATSP0`; the adapter then searched again on the next request,
and a search that starts with the non-CAN protocols outlasts every discovery
deadline. All 510 addresses were silent, and each header change answered
`STOPPED`, which may account for part of the `stopped` count above.

**Fixed.** The primary bus is selected by the protocol already negotiated. Same
truck, same sequence: 35 modules, 6 primary and 29 secondary.

### Mode 06 called passing tests failed, and most of the rest marginal

The same truck returned 54 service 06 results — not the zero recorded before —
and the app called 19 failing with the MIL off. Every one used a unit id of
`0x80` or above, which J1979 defines as signed, compared unsigned. Of the rest,
23 were "within ten percent of failing" because a limit of 0 or 65535 (no limit
at all) was measured against.

**Fixed.** Signed ids compare signed; a limit at the end of the range is no
limit. Same truck: 0 failing, 1 marginal, a genuinely two-sided boost test.

### Community signals were misread wherever a reply holds more than one

Found on 2026-12-22 by reading OBDb's own schema and tools beside ours. A value
that starts part way through a reply was read as one bit: 102 of the 110 signals
for the Odyssey, 267 of 582 for the Camry. 29-bit addresses, which OBDb writes
short (`DA26`), were sent as they stood. A year range with a gap in it matched no
year. "No value" markers were shown as readings.

**Fixed,** with a test for each from OBDb's own entries. Not yet read on a real
Honda. The 74 confirmed on the F-250 in September start at the beginning of
their reply, which is why none of this showed there.

### Community signals were never asked on the bus their module is on

Every OBDb definition was sent from the primary bus. On the F-250 the body
modules are on the second bus, so all 349 definitions tried came back `NO DATA`
and were reported as not describing the vehicle.

**Fixed.** 74 now decode on the truck, from OBDb's make-level `Ford` set (the
`Ford-F-250` set is empty; the fetch now falls back to the make's). Two agree
with standard readings from the same visit: coolant 29.9 °C against PID 05's
30 °C, battery 12.3 V against `ATRV`. The odometer (157,473.8 km) and all four
tire pressures (52.8 / 54.1 / 60.3 / 60.6 psi) were confirmed by the owner
against the dash. These are the first community signals verified on a real
vehicle, and they are recorded against the VIN as established. The rear inner
pair read 150 psi on a single-rear-wheel truck: a no-sensor value, recorded as
ruled out.

### Ford modules refused every standard name, and answered Ford's own

Measured 2026-09-28 on the 2019 F-250: all 36 modules refused F197, F187, F18A
and F191 (`requestOutOfRange`), so 34 stayed "Module at ...". 32 of 35 answered
F188, F113 and F111 with Ford part numbers; 744, 776 and 7F1 answered none.

**Fixed, in part.** Those are read, and a module is named when its part-number
base is listed in `vehicle-profiles/ford/modules.yaml`: 12 of 36 named on that
visit. Fourteen more bases were added on 2026-12-22 from the part numbers and
public address lists, which should name 15 more; not yet seen on the truck.
723, 757, 766, 7B2 and 7C5 are recorded and not guessed at. Two more module paths found not switching buses on
the way — the capability probe, and the identity view, which also wiped the
scan's identity — are fixed.

### Diesel exhaust fluid is a legislated PID, not manufacturer data

The truck supports about 40 standard PIDs this build had no decoder for,
including DPF (7A), NOx reagent (85), aftertreatment status (8B) and DEF sensor
(9B). DEF level is now decoded from 9B and 85, which agree at 41.2 %. The
others wait for a documented byte layout; raw engine-off bytes for all of them
are in the session scratchpad of 2026-09-28.

### A long UDS fault reply was cut off by a timeout

One `59 02` reply on the 2012 F-250 announced 407 bytes and ended in `timeout`
partway through. Every code in it was lost, and the module was reported as not
answering.

**Fixed, without the vehicle.** Both fault reads keep the whole records that
arrived and say the list stopped: how many bytes were announced, how many came,
and that it is not the module's whole fault memory. Only these reads accept a
partial reply; anything read back to verify a write still refuses one. Tested by
replaying the simulator's session with the last frame of a three-record list
removed, not yet against the 2012 truck.

---

## What is built

- **What a failing part looks like and roughly where it is.** A turning 3D
  vehicle in one of four typical shapes, with the area a finding is in lit up
  inside it. Seventeen kinds
  of part, each with a drawing, a description and where to look, shown for a
  trouble code, a full-scan fault, a self-test that is failing or close to it,
  and an inspection finding. Read from the published ranges of generic codes
  and self-test ids, never from a model. Looked at in the running app against
  the virtual truck; not looked at in an inspection by a real model.
- **Configuration writes**, behind an approval the core issues for one
  specific change, the full precondition list, and mandatory read-back
  verification. A module answering "accepted" is not treated as a changed
  setting, and a write whose outcome could not be read is reported as not
  known rather than as failed.
- **Nothing reaches the vehicle as a write without the safety gate's
  authorization for exactly that.** Every request passes one place that lets
  reads through by service and refuses anything else that does not carry it.
  A community signal file can only describe reads, and the API answers
  requests from this computer only. Tested against the simulator and by
  switching each guard off in turn; the read-back retries have not run on a
  real module.
- **A reading is taken from the PID the engine has it on.** Coolant
  temperature, intake air temperature and air flow asked for by their older
  names are read from the newer PIDs on an engine that has only those, for
  live data, the assistant and guided tests alike. On the virtual Odyssey
  only.
- **Reading a feature's current setting**, including the case where no mapping
  exists — which reports what is known, what is not, and the four steps that
  would establish the rest.
- **Configuration capture and diff**, the procedure that turns an unmapped
  feature into a mapped one.
- **Per-operation verification.** Reading and writing carry separate evidence,
  and write evidence is absent by default.
- **Evidence-derived confidence.** The report type has nowhere for a model to
  rate itself; confidence is computed from what a finding cites.
- **Adversarial replay tests.** A scripted provider replays a badly-behaved
  model so the guarantees can be tested without spending API credit.
- **A checkup on connecting, with no model.** The core names the car, reads the
  main computers, asks every computer, and ranks what it found into one answer
  with what to do next (`core/diagnostics/src/checkup.rs`). Every computer is
  asked by itself only once a week and never while moving, because it holds the
  adapter for minutes. Run on all three virtual vehicles with real look-ups, and
  on the 2019 F-250 on 2026-12-23: it started by itself, took 164 seconds, 100
  of them searching for computers, and the tire pressures it showed matched the
  dash. Later checks now ask only the computers already found; **not yet timed
  on the truck**.
- **Three outside sources, asked on connecting.** NHTSA vPIC for the model,
  engine and body, OBDb for what else that model answers, NHTSA's recall service
  for that model and year. The VIN is sent without its serial number. On unless
  turned off in Settings; every reply is kept. This replaced "on request only":
  the button was pressed every time, and OBDb's answer reached no screen.
- **Knowledge kept against the VIN, and a number for it.** What a visit
  establishes — the protocol it reached the vehicle on, the PIDs each module
  supports, what each module reports about itself, a module that refused a read
  and why — is stored against the VIN. The scorecard turns that into counts, so
  whether a second visit starts ahead of the first is measurable rather than a
  feeling.
- **An Android build of the same app.** The core, the API and the interface are
  shared; a Kotlin plugin reaches a paired adapter over Bluetooth Classic and is
  listed and opened like a port. CI builds a debug APK on every push and a
  signed one for every release.
- **What one device records, another can take in.** A database export from
  one install merges into another's: sessions are filed under the vehicle by
  its VIN, the newer finding wins, and a session exported while still open is
  finished by a later export. Measured on a copy of the development database:
  78 sessions and 177,235 events came across identical, and a second import of
  the same file added nothing.
- **Two devices kept in step through the owner's Google Drive.** Run against
  Google itself on 2026-12-23, a Pixel 9 and a Windows PC on one account: eight
  recordings sent by the phone arrived complete on the PC, one from the PC
  arrived on the phone, and a chat begun on the phone was read on the PC. Facts
  that disagree have been settled only between test devices.
- **Photos and short videos in *Ask*.** A photo from the phone's camera was
  answered by a model on the owner's own PC (Gemma 4 12B through Ollama): it
  read three fault codes off a picture of a screen, all right, in 8 seconds. A
  video has been sent only in tests.
- **Chats that are kept**, continued later and synced, without their photos
  (#85).
- **Which software a module runs, and whether a file is that software.** A
  module's calibration identification and verification number are read with
  their evidence. Every identifier it does not give is kept with why: not
  supported, refused, no answer, unreadable or not asked. A calibration file
  on the computer is judged against them: exact only when the module's own
  identification equals one declared for the file. Every result says whose
  word the match rests on, and that who made the file is not established.
  A file can be added from the screen. The AI model has the same search as a
  tool (`find_calibration`). Nothing is downloaded and nothing is written.
  Checked against the real Odyssey's recorded bytes for the calibration
  identification, verification number, name and six refused identifiers. The
  button itself has not been pressed on the vehicle.
- **What is inside a calibration file, as far as its header.** `.rwd.gz` is
  read as gzip holding an RWD package, and the header of an RWD package is
  read. Tested against files built to a public description of the format. No
  real RWD file has been through it.
- **Sessions replay without the vehicle.** A recorded session exports as a
  transcript with the VIN anonymised, and CI replays recorded sessions and fails
  when a replay discovers less than the original did.
- **A second virtual vehicle that is not a Ford in any way the Ford was
  convenient.** A 2023 Honda Odyssey: petrol, 29-bit CAN, its engine at
  `18DAF110` and transmission at `18DAF11E` as measured on the real one, and a
  freeze-frame answer the Ford never gives. Running every flow on it found
  five things that were only right on the Ford: procedures that looked for
  `7E8`, 29-bit replies with no request address, a missing freeze frame read
  as an adapter failure (and a `0000` one as a frame for P0000), an empty
  settings list with no reason, and screens that called every vehicle a
  truck. A simulator is not a car: #39 still needs the real one.
- **A third, from before CAN.** A 2004 Toyota on ISO 9141-2. It found that
  every pre-CAN reply had its checksum read as data, and multi-frame replies
  joined wrongly (the VIN and fault lists came out garbled). It also found
  that the full scan and the module probes asked CAN questions down a
  K-line and reported the silence as the vehicle's. The frame format now
  follows the ELM327's documented output; no pre-CAN vehicle has been
  connected.
- **A phone app that goes on the drive** (0.8.0). Below 760 px the app has
  a bottom bar, one main button per screen and large live tiles; Back closes
  the top sheet before it leaves the app. It connected to a real adapter
  from a Pixel 9 and recorded a 71-minute drive. While an adapter is linked a
  foreground service keeps it reading off screen; that service has not yet
  run on a drive.
- **Garage, Ask your mechanic and per-car dashboards** (0.8.0). One card per
  car with its visits and last codes, a name you choose, and a way to fold a
  visit with no VIN into a car. Each fault code opens Ask with the code, its
  meaning, where the part is and the freeze frame written out. The Live
  dashboard keeps its order, styles, sizes and warning limits per car.
  Tested against the virtual vehicles; on the phone, the F-250's drive was
  kept under its card with its dashboard. Ask your mechanic has not been
  used at a real car.
- **Android Auto, sideloaded** (0.8.0). The car screen shows the readings
  marked for it and the fault codes, through the phone app. Android Auto
  lists it only when installed with `scripts/install-for-android-auto.ps1`;
  checked on a Pixel 9 with Android Auto 18.1, where it appears in
  *Customize launcher*. Not yet opened on a car's display.
- **The agents already on the computer, and a Mechanic council** (0.7.2).
  *Ask* can run on Claude Code, Codex or Gemini CLI under the owner's own
  sign-in, with each agent's own tools off, so every read of the vehicle
  still goes through the same tool registry and safety gate as any other
  model. A council of two to five models gives its view of the same readings
  and the answer shown is the merged one, with each member's opinion folded
  under it. The VIN is held back unless every member may have it. Ask only:
  inspection reports still use one model. Tested against the simulator and
  scripted models; a real signed-in Claude Code answered in the expected
  shape, Codex and Gemini have not answered a real turn, and the Windows
  discovery paths are unit-tested only (`docs/MECHANIC-COUNCIL.md`).
- **Free models through OpenRouter.** A key with no credit uses free models,
  picks the next when one fails or is withdrawn, and stops at the daily
  allowance with the reset time. One real inspection has run on a real key
  (2026-12-21, on the F-250). On the evening of 2026-12-23 all five free models
  that accept a picture were busy, failing or silent, so a photo got no answer
  from them. The list of what each did is in the app's log.
- **Updates are checked before they are kept.** A downloaded installer must
  match the SHA-256 its release states, in `SHA256SUMS.txt` and in GitHub's
  record of the file. That catches a damaged or swapped download; it does not
  replace signing, which is what would catch a replaced release.

## Pending, as of 2026-10-04

Desk work that is ready to pick up:
- PID 13 (which O2 sensors are present): the two sources disagree on which
  nibble is bank 1. Needs a third source before it is decoded.

Needs the vehicle or the owner (steps in `docs/AT-THE-CAR.md`):
- #54 cold-start baseline on the F-250 (`dev-core.ps1 -Db` is ready).
- The 2023 Odyssey again, to check what was fixed after its first scan and
  the four new readings (`docs/AT-THE-CAR.md`, 3a). Its first scan is done and
  its replay is in CI (#39, #59).
- #64 a second phone drive, now that readings should carry on off screen:
  count the gaps against the first drive's 38 minutes lost. Open WTFault on
  the car's display while there. The first drive connected and recorded.
- #65 repeat the OpenRouter inspection on the F-250 with the fixes above. The
  first ran on 2026-12-21. Rotation and the daily cap are still tested only
  against a fake OpenRouter.
- A way to sign releases, then #48's unattended install. The SignPath
  Foundation route did not go ahead (#62 is closed), and none is chosen yet.
- Pre-CAN support has only met the simulator; the first K-line or J1850 car
  is its real test.

## What is not built

Honest gaps, in the order they matter.

- **Where a part is on your vehicle.** The picture is a typical part and the
  highlighted area is where that kind of part is on any vehicle. This project
  has part locations and photographs for no vehicle. Manufacturer-specific
  codes, most body and chassis codes and network codes name no part, and a
  code whose cause could be several parts shows an area only. The body shape
  is picked by hand once: it is not read from the VIN.
- **The Android app has met one adapter, on one drive.** A Pixel 9 read the
  2019 F-250 through an STN adapter for 71 minutes on 2026-12-16 (#64). No
  ELM327 clone has been tried from a phone, and the fix for Android freezing
  the app off screen has not run on a drive. The Android Auto screens have
  not been opened on a car's display. The two things a drive needs from the
  phone have run in an emulator, not on a phone: a database export and a CSV
  export are staged in the cache and the share sheet opens with them, and the
  window flag keeps the screen on past its timeout and lets it sleep once
  cleared (`scripts/android-device-tests.sh`, the `android-emulator` CI job).
  Whether the Bluetooth plugin sets that flag while a real link is open, and
  what an app picked from the share sheet does with the file, are untested.

- **Both outside sources have been used from a driveway once** (2026-09-28,
  the 2019 F-250). vPIC decoded it as a 6.7 L V8 diesel F-250 and settled the
  model on the scorecard; OBDb had nothing for the model and the make-level set
  was fetched instead. One vehicle, one make.
- **An OBDb signal set is a list of claims, not measurements.** A fetched set
  says what somebody recorded for this make and model; nothing in it is verified
  until it has been read on the vehicle in front of you, which is what the
  finding it records says. It also does not shorten the mapping problem below —
  OBDb documents signals, never configuration.
- **One verified configuration mapping ships, and one is not a catalogue.**
  AutoLock on the 2019 F-250 was written to a real truck on 2026-09-11 — DID
  `DE0E`, byte 4, `01` → `00` — and confirmed by the owner seeing it change on
  the dash after an ignition cycle. That is the whole of it. Every other
  catalogue entry still has `mapping: null`, and the honest reading of one
  success is that the mechanism works, not that the catalogue does. This closes
  with profile files, not releases.
- **The write needed a key cycle before it showed.** The module accepted the
  write and reported the new value immediately; the dash kept the old behaviour
  until the ignition was cycled. Any feature whose verification does not include
  a key cycle has not actually been verified.
- **Windows only in practice.** The core is portable and CI builds it on Linux;
  the desktop shell has only ever been built and run on Windows.
- **Mode 06 unit scalings unverified.** Pass/fail and margin are exact because
  both sides share the scaling; the units are a best guess and labelled as one.
  A 2019 F-250 returned 54 on 2026-09-28; earlier visits recorded none, and why
  is not known.
- **Procedures know which engines they apply to, from one kind of signal.**
  Each procedure declares its engines, and the engine's own PID `0x51` is read
  before anyone is asked to do anything: `warm_idle` (fuel trims) is not
  offered to a diesel, and a diesel holding 2500 rpm is measured without the
  fuel trims it cannot have. Fuel trims are the only signals this build knows
  to be engine-specific; an engine that does not answer `0x51` is given every
  procedure, as before.
- **Few diesel-specific signals.** DEF level is read; DPF pressure,
  regeneration state and SCR data are carried by legislated PIDs the truck
  supports (7A, 8B, 85, 83) and are not decoded, for want of a documented
  byte layout.
- **Pre-CAN vehicles are read from the documentation, not from a car.** J1850
  and K-line replies follow the ELM327's documented frame format and are
  tested against a simulated 2004 Toyota; no such vehicle has been connected.
  On them the full scan reaches the emissions modules only, self-test results
  (whose pre-CAN layout differs) are not decoded, and nothing that needs UDS
  is offered.
- **A calibration file has to be supplied.** No source of manufacturers'
  files is built in and nothing is downloaded, so for nearly every module the
  answer is that none was found. Honda's own service tool folder is searched
  when that tool is installed; it has been on no machine this was tested on.
  On the 2023 Odyssey only the engine and transmission say what they run; its
  other eleven modules refuse every standard identifier.
- **A calibration file is never opened past its header.** The software inside
  is not read, decoded or compared. What an RWD header value means is not
  publicly described, so an identifier found in one makes a match partial and
  never exact. Nothing establishes that a file came from its manufacturer.
- **No manufacturer-specific decoding.** Everything is the public standard,
  which is why it works across brands and also why a module can answer with a
  code nobody has a description for.
- **A setting from a profile cannot be changed until it has been verified on
  the vehicle.** A profile can be added from the Settings screen and is listed
  on the next connection, but its mappings arrive unverified whatever the file
  claims, and only a verified mapping permits a write. Verifying one is still
  the hand procedure: capture, change the setting some other way, capture,
  compare. Nothing finds a mapping for you, online or otherwise.
- **Profile import has never been used with a real shared profile.** A YAML
  file can be dropped in the folder, pasted, or fetched from an `https://`
  address after a preview of what it would change; nobody has published one.
- **The second bus is reached by the app, on one truck.** On 2026-09-11 a 2019 F-250's secondary bus was mapped by hand
  through the adapter: 500 kbit/s on pins 3 and 11, 29 modules answering
  TesterPresent across `700-7FF`, 22 of them holding as-built configuration
  blocks. The app had been seeing two modules and calling that the vehicle.

  Everything that measurement exposed has been fixed — the bus type no longer
  names a speed, the capability flag is actually set, the switch uses the
  commands measured to work, discovery sweeps by address instead of
  broadcasting, and the range reaches the `7F1` where a real module answered. A
  full scan now sweeps every bus the adapter can reach rather than only the one
  it started on, and puts the adapter back where it found it.
  Run on 2026-09-28: the module scan and full scan both found the 29 modules
  the hand measurement found, at 500 kbit/s. One vehicle, one adapter.
- **Silence on the second bus stays silence.** An adapter that accepts every
  bit-rate command is not necessarily wired to pins 3 and 11, and nothing on the
  wire distinguishes "this vehicle has nothing there" from "this cable cannot
  hear it".
- **Security gateways are known from a table, not measured.** One entry: the
  FCA / Stellantis Secure Gateway, from public documentation. A listed vehicle
  is told about it and its write plans say so; a module measured accepting
  writes overrules the listing. No gateway vehicle has been connected.
- **Mazda as-built files are imported, not yet checked against the car.**
  The file's format is confirmed on a 2016 Mazda3; its block numbering is
  not, and *compare to factory* on that car is what would settle it.
- **No configuration mapping can be obtained without a vehicle.** There is no
  open, redistributable dataset of as-built bit meanings for any manufacturer:
  OBDb documents signals rather than configuration, the one open Ford decoder
  found covers a single infotainment module and keeps its definitions in code,
  and the rest is forum prose. A mapping therefore comes from measuring a
  vehicle — capture, change the setting by some other means, capture, diff — and
  that middle step is not a software problem. Candidates from community
  documentation can be carried, and this build will read one and refuse to write
  it, which is the correct behaviour and also a hard ceiling on how much can be
  finished at a desk.
- **Provider API keys go to the OS credential store** where there is one. On a
  machine without one the key stays in the settings file in plain text, and the
  Settings screen says so against that key rather than leaving anyone to assume
  otherwise.
- **Problem reports have only come from the owner.** Releases send them to the
  owner's server from 0.9.1 on, when somebody presses Send. It has run since
  2026-12-22 and nobody else has used it yet, so how it holds up to strangers is
  known from tests: what it refuses, and that a report written to give an AI
  orders is kept and shown as a stranger's words.
- **A false record that is not about safety is still passed on.** The assistant no
  longer calls a car safe on the strength of a record, and orders planted in one
  are left out (`docs/SECURITY.md`). A plain lie about something else reaches the
  person as somebody's word.

## Permanently out of scope

Not gaps. Decisions, and no amount of evidence changes them.

Anything in the braking, steering or throttle path. Immobilisers and keys.
Writing firmware: programming, flashing or modifying a calibration. Anything
that defeats an emissions control. See `docs/SAFETY.md`.

Reading which software a module runs is not writing it, and is built; see
`docs/CALIBRATION.md`.
