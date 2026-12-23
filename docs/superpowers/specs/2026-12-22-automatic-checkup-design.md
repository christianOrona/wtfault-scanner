# Automatic checkup: design and plan

**Approved 2026-12-22.** Connecting to a car should end in one answer and one
thing to do next, without a model and without knowing which tab to open.

## Why

Walked on a phone against the virtual truck, as somebody new:

- The first screen after connecting did not name the car. It said "No model is
  set up yet" (meaning the AI) and its main button opened settings.
- Codes said "Nothing has gone wrong". It had asked one computer. A full scan
  of the same truck found two faults.
- Everything looked up online was behind a button. NHTSA's answer showed on one
  card. OBDb's signals showed nowhere, and loaded only after a restart. A kept
  set was never offered again: `Ford-F-250` was empty in September 2026 and has
  306 commands now.

## Goals

1. Connecting runs a checkup by itself and shows each step as it happens.
2. It ends in a ranked result in plain words with one next step. No AI needed.
3. The online lookup is part of it, on by default, with an off switch.
4. What the lookup taught is on screen: readings that answered, and recalls.
5. The result can be shared as a picture that identifies nobody.

Not goals: diagnosing causes, prices, saying a car is safe, live charts of
community readings, anything that writes to the car.

## Approaches

- **The screen runs the steps** through the routes that exist. Least code, but
  a reload or a phone putting the page to sleep loses the checkup.
- **The core runs the steps, the screen shows them** (chosen). It survives a
  reload, the result is kept per car, and other screens can read it.
- **Ask the AI to do it.** Slow, costs requests, and needs a model set up.

## Decisions

**What is sent.** The VIN goes to NHTSA without its last six digits, which are
the serial number. NHTSA gave the same answer for the invented VIN of the
virtual truck with and without them (2026-12-22, 63 fields each). GitHub gets a
make and model, NHTSA's recall service a make, model and year. This replaces the
roadmap's "on request only" rule. `docs/CODE_SIGNING.md` says so.

**When every computer is asked.** That takes minutes and nothing else can use
the adapter meanwhile, so it must not get in the way of a drive with live data
on. It runs by itself only when the car has no complete checkup in the last
seven days *and* it is standing still. Otherwise the quick part runs (VIN,
emissions modules, their codes) and the screen shows the last complete result
with a button. It can be stopped, and what was found by then is kept.

**Order.** VIN, look-up, emissions modules, their codes, every computer, extra
readings. A step that fails is shown as failed with its reason and the rest go
on; only a lost adapter ends it.

**Ranking.** Failing now before stored; then brakes, steering and airbags, then
engine and transmission, then body, then network messages. The same code from
the same module is one problem. The words come from the catalogue, else the
module's name with the failure type. Nothing is guessed: with neither, the code
and module are shown.

**Wording.** Never "safe" or "nothing is wrong". Clean is "No fault codes in the
N computers that answered", and computers that did not report are counted.

**Next steps** are data (`vehicle-profiles/generic-obd/next-steps.yaml`), keyed
by how the part failed. They are checks a person can do or take to a shop. They
never tell anybody to clear a code.

**Extra readings** are OBDb signals with one of a dozen plain meanings: odometer,
tire pressures, transmission and oil temperature, battery, fuel. For each, up to
three definitions are tried, this model's before the maker's. One is shown only
if it decodes inside its own stated range and a plausible one. They are marked
"unverified", as every community reading is.

**Recalls** are for the model and year, not for this car. The screen says so and
links to NHTSA's own VIN check. None found is "none listed under this name",
because NHTSA files some cars under another name (`F-250 SD`).

**The picture** has the car's year, make and model, the result, and the app's
name. No VIN, no odometer, no plate, no location.

## Screens

Rules: `docs/PHONE-UI.md`. The existing tokens, `Glyph`, `Sheet`,
`PhoneActions`, `Disclosure` and `.card`; one primary action per screen.

- **Check (phone) and Inspect (desktop)** open on the checkup. While it runs:
  the car's name, the steps, Stop. When done: the result, the top problem with
  "What to do", the others as rows, new readings, recalls. On a phone the one
  sticky button is "What to do", or "Check every computer" when that has not
  been done. The AI report and the quick checks follow, folded or below.
- **What to do** is a sheet: what it means, what to check, where it is, Ask your
  mechanic.
- **Codes** says it asked one computer, and offers the whole car.
- **Settings** has the lookup switch, with what is sent and to whom.
- "No model" becomes "AI not set up" wherever a car is in the same sentence.

## Plan

1. `core/decoders`: shortened VIN, `recalls.rs`, `next_steps.rs`, `DecoderSet`
   takes a new signal set without a restart.
2. `core/session`: migration 8, `checkups` (per VIN) and `online_replies`;
   a looked-up name on the vehicle row.
3. `core/diagnostics/checkup.rs`: ranking, headline, extra readings, scan
   progress and stop, emissions-only module scan.
4. `apps/api`: `checkup.rs` runs it; `GET/POST/DELETE /checkup`,
   `POST /export/image`, `POST /settings/online`. Lookup addresses are
   configuration, so tests use a local server.
5. UI: `useCheckup`, `Checkup.tsx`, `ShareCard`, Settings, Codes, wording.
6. Look at it at 393 and 1280 px wide against all three virtual vehicles.
7. Docs, `scripts/check.ps1`, commit.

## Review focus

- No network at all: the checkup finishes, says the lookup was not possible, and
  does not wait long.
- The adapter is unplugged halfway: it stops and says so.
- A car from before CAN: no address sweep, no extra readings, still a result.
- The car is moving when the app connects: every computer is not asked.
- Stop pressed during the sweep: the adapter is free within a second or two.
