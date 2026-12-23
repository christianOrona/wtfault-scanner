# At the car

Everything still open that only a person with a vehicle (or a key) can finish,
as steps to follow. Each one says what it closes and what to bring back.

Before any of it: install the latest release (or run from source), and close
the desktop app before running a script; it holds the adapter and the
database.

After every session, whatever it was for, export it as a replay so CI can
hold the core to what that vehicle showed (#59). The VIN is anonymised and the
export refuses to write if any trace of it is left:

```powershell
scripts\export-replay.ps1                                    # list sessions
scripts\export-replay.ps1 -Session <id> -Name <year-make-what>
```

Commit the `.transcript` and `.baseline.json` it writes under
`core\diagnostics\tests\replays\`.

## 1. Baseline the F-250: cold start against everything learned (#54)

Nothing is deleted. A cold start is the core on an empty database of its own.

```powershell
# Cold: a brand-new install, on the truck.
scripts\dev-core.ps1 -Serial COM4 -Db $env:TEMP\cold.sqlite
#   in the app or over the API: connect, identify, scan, full scan
scripts\scorecard.ps1 -Vin <VIN> -Api http://127.0.0.1:8788/api/v1    # "cold"
#   stop the core (Ctrl+C)

# Learned: the app's own database. No vehicle needed for this half.
scripts\dev-core.ps1
scripts\scorecard.ps1 -Vin <VIN> -Api http://127.0.0.1:8788/api/v1    # "learned"

scripts\scorecard.ps1 -Diff scorecards\<cold>.json, scorecards\<learned>.json
```

Bring back the diff, for `STATUS.md` under findings from real sessions.

## 2. Check what was fixed at a desk, on the F-250

These were tested against the simulator and recorded sessions only.

- **Freeze frame with nothing stored.** On the engine module with no
  emissions fault: *Codes* → *Read freeze frame* should say no snapshot is
  stored, not fail.
- **A long fault list that stops part-way.** The 2012 F-250 cut one off at
  407 bytes. A full scan there should show the codes that arrived and say the
  list is incomplete.
- **Clearing a body module's codes** goes over UDS on its own bus. Only if
  there is a code you actually want gone: clearing cannot be undone. The
  result should name the module as cleared, or say why not.

## 3. A second manufacturer, end to end (#39)

The Mazda 3, or the 2023 Odyssey. What this tests is whether every empty
result comes with an honest reason. A screen that shows nothing and says
nothing is the bug to report, even if nothing crashed.

1. Connect. The checkup runs by itself: it should name the car (year, make and
   model), show its steps, and end in one answer. Time it, and note how many
   computers answered.
2. *Rescan*, then *Full scan*. Note how many modules each finds and on which
   bus.
3. *Inspect* the engine module; *Live data* for a minute; *Guided tests* →
   *Warm idle* (petrol only).
4. Compare every reading under *This car also tells us* with the dash. Then
   *Settings on the car*: expect no settings listed, with a note
   saying the catalogue has none for this make.
5. *Inspect* → *What this module answers* → *Probe*, on each module. It reads
   only. A range it did not ask should say why.
6. Export the session (above), named e.g. `2023-honda-odyssey`.

Bring back the transcript, and a note of anything that was empty without
saying why.

## 3a. Back on the Odyssey: what was fixed after its first scan

The first scan (2026-10-04) found five things; the fixes have only met the
simulator. With the OBDLink MX+, engine running:

1. Connect, *Rescan*, *Full scan*. Stay or leave the tab as you like: the
   result should still be there. The scan should take about a minute less
   than the 2 min 16 s it took, and the *second bus* note should say nothing
   acknowledged the requests.
2. In the full scan, the module at `18DAF128` should no longer be marked as
   cut off.
3. *Inspect*: the readiness card should fill in by itself after the scan.
4. *Live data*, Advanced: pick `coolant_temp_sensor_1`, `odometer`,
   `intake_air_temp_sensor_1`, `maf_sensor_a`. The dashboard should open with
   the coolant temperature on it without being asked. Read the odometer on
   the dash at the same moment and write down every digit: the first
   session's reply decodes to 27,234.7 miles and the dash was noted as
   27,224. The reading is in kilometres.
5. *Inspect* → *Software on this module*; steps in
   [CALIBRATION.md](CALIBRATION.md).
6. *Guided tests* → *Warm idle*, engine warm and idling. The coolant row
   should show a temperature read from `coolant_temp_sensor_1` and tick at
   80 degC, and *Measure* should come back with fuel trims, air flow and both
   temperatures, nothing listed as missing.
7. *Live data*, Advanced: the wide-range oxygen readings
   (`o2_wide_s1_lambda` should sit near 1.0 at a warm idle),
   `evap_vapor_pressure`, the four `secondary_o2_trim` readings and
   `engine_friction_torque`. None has been read on any car.

Bring back the readings, the dash odometer, the scan time, and anything empty
without a reason.

## 4. The phone as the scanner (#64)

1. Install the `.apk` from the latest release.
2. Pair the ELM327 in Android's Bluetooth settings.
3. Open the app, pick the adapter, connect, full scan. Leave the phone alone
   for a minute past its usual screen timeout: the screen should stay on.
4. *Sessions* → *Export database*, and send it to your Drive from the share
   sheet.
5. On the laptop, download it, then *Sessions* → *Import database*. The
   preview should list the phone's session under the truck's VIN.

Bring back whether the full scan finished, whether the screen stayed on,
whether the file reached Drive, what the import preview said, and anything
that differed from the laptop.

Only once that works, a drive: mount the phone, start *Live data* before
moving, drive, stop, and export the database again. Nothing on the screen
needs touching while the vehicle moves.

## No car needed, but needs you

- **Sessions already recorded on another make (#59).** If the app's database
  holds a session from the Odyssey (or any non-Ford), it can become a replay
  without another visit: `scripts\export-replay.ps1` lists every session, and
  exporting one is the same as above. Each one makes CI fail when a change
  makes that vehicle discover less.
- **OpenRouter (#65).** About ten minutes, no car: the virtual vehicle's VIN
  is made up, so nothing real is sent. Everything short of a real key is
  covered by `apps/api/tests/openrouter.rs`.
  1. Make a free key at openrouter.ai/keys. No credit is needed.
  2. In the app, *Settings* → *Add OpenRouter (free models)*. Paste the key,
     leave the model on `auto:free` (Automatic), *Save*.
  3. Press *Test*. Expect "The key works. The account has no credit, so free
     models allow 50 requests a day." and a count of free models. Open the
     model list: *Automatic* first, then the free models one by one.
  4. *Connect* → *Virtual vehicle* (the F-250).
  5. *Inspect* → *Inspect this vehicle*. Done when it reaches a report that
     names the truck's stored codes (P2463, P242F and P2002 in the default
     scenario). One inspection uses roughly 10 to 30 of the 50 daily requests.
  6. If it stops instead, note the exact message. "The free allowance for
     today is used up" with the reset time is correct behaviour, not a bug.
     Anything else (a 401, "no free model answered", a broken reply) is worth
     a copy of the message and the time, since OpenRouter may have changed.
  7. Android: steps 2 to 5 again in the emulator or on the phone.
- **Signing** is not decided: the SignPath Foundation route did not go ahead
  (#62, closed). #48's unattended install waits on whichever is chosen.
- **The report endpoint (#50)** is built (`apps/report-endpoint`, see
  `docs/REPORTS.md`) and needs somewhere to run. Its address then goes in
  *Settings* → *Sending what you share*, or into a release through
  `AIM_REPORT_ENDPOINT`.
