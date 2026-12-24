# The tour

Everything the app does, with pictures, and why it works the way it does. The
short version is the [front page](../README.md).

## Three codes, one filter

The check engine light comes on. The truck still runs. **What was it doing when the computer logged the fault?**

Try **Inspect → Read snapshot** on the virtual F-250. Two confirmed faults point
to the same diesel particulate filter. One mentions soot, the other ash.
Select either finding to see where to look, then open **Fault codes**.

![Three distinct codes and four records, with the saved freeze frame for P2463 and links to P242F and P2002](screenshots/desktop-codes.png)

Pick `P2463` and click **Read frame**. The engine computer saved **748 rpm,
89 °C coolant and 0 km/h**. The truck was sitting still. A snapshot taken
just now shows **1,085.25 rpm**. Both readings are right. One is the
moment the computer recorded the fault. The other is what the engine was
doing when we asked.

**Why four rows for three codes?** The truck reported `P2463` twice, once as
confirmed and once as permanent. You can see both records, open the raw reply,
or ask your mechanic what the codes have in common. The code points to a
place to investigate. It can't tell you which part to buy.

---

## Your truck, your gauges

Open **Live data** and hit **Start**. Click a gauge to put its last 30 seconds
on the graph. Leave it running while you look up a code, then come back to
see what changed.

![Four animated gauges for engine speed, road speed, coolant and load, with a 30-second RPM trace and saved dashboard layouts](screenshots/desktop-live.png)

**Taking the trailer out?** Stop the stream, open **Edit layout** and choose
**Towing**. Pick the readings your vehicle supports, give coolant a warning
limit and save the layout for this vehicle. Switch back to **Daily drive**
when you unhitch.

<details>
<summary><strong>Look inside the dashboard editor</strong> · layouts and colours</summary>

![Dashboard editor showing a four-gauge preview and controls for choosing and rearranging readings](screenshots/desktop-dashboard-editor.png)

- Choose **Dial**, **Number**, **Bar** or **Trend** for each reading.
- Change its colour, width and warning limits. Switch between metric and US units.

</details>

---

## It shows you the part

`P2463` tells you nothing. "Diesel particulate filter" tells you little more if
you have never seen one. So when something is failing, or about to, the app
draws a vehicle like yours, lights up the part of it to look in, and tells you
what you are looking for.

<div align="center">

<img src="screenshots/hologram-shapes.gif" alt="A car, an SUV, a pickup and a van, each a wireframe of light with a different part glowing: a catalytic converter, an ignition coil, a fuel filler cap and a battery." width="720">

</div>

- **A car, an SUV, a pickup or a van**, with the engine, gearbox, exhaust,
  fuel tank, battery and brakes inside it. The system the fault is in glows,
  and a label follows the part as the vehicle turns. Drag it to look from
  wherever you like.
- **What it is, in words.** "A metal canister built into the exhaust pipe,
  about the size of a loaf of bread" gets you further under a car than a part
  name does. Seventeen kinds of part have a drawing, a description and where
  to look.
- **Wherever the app tells you something is wrong.** Under your trouble
  codes, beside a self-test that is failing or wearing out, on a fault from a
  full scan, and on every finding in an AI inspection.
- **Read from the code, never from the AI.** Which part a code is about comes
  from the published standard. The model is not asked where anything is, so
  it cannot point you at the wrong end of the car.

It is a typical vehicle and a typical place, and the app says so under every
picture. Nobody has measured where the part is on yours, and a code that could
be several parts, like a misfire, lights up the area and names none.

---

## AI that shows its receipts

![An AI inspection report: a verdict, a cost range labelled as an estimate, and a finding labelled measured with links to its evidence](screenshots/report.png)

Not a mock-up and not edited: this is what the app produced, written up by
Claude. Every line marked `measured` links to the bytes it came from.

The model can be wrong. What it cannot do is hand you a guess wearing the label
of something your car said. Three sources, always labelled, never blended:

```
  measured        read from YOUR vehicle, this session, with the raw bytes
  code catalog    the standard SAE description
  AI knowledge    the model's own reasoning — NOT checked against your car
```

![A cost estimate from the report, labelled AI general knowledge, with a range and the basis for it](screenshots/estimate.png)

A repair cost is always the third kind and always a range. A scanner that shows
you a confident dollar figure is showing you a guess wearing a number's clothes.

![Flight recorder showing timestamped adapter requests, replies and decoded measurements](screenshots/desktop-recorder.png)

Every number is one click from the adapter exchange that produced it. Not a log
file to go digging in: a click, from the claim to the bytes. That is what makes
"it does not make things up" something you can check rather than something we
say.

Four rules it will not break:

- **A measurement can only come from the vehicle.** There is no path by which a
  model's prose becomes a value in the measured column. That column is filled
  from what the adapter returned and nothing else.
- **It says "I don't know."** An unnamed module is "the module at 768", not a
  guess at what it probably is. The report above does it: a chassis fault this
  build has no description for is reported as exactly that.
- **It tells you what it could not check.** Every report carries the list,
  because a clean scan is not a clean car.
- **A change is not believed until it is seen.** A module answering "accepted"
  is not a changed setting. The record is read back and compared.

---

## What it does

### Diagnose

**Plug in, and it checks the car by itself.** It names the car, asks every
computer in it for its faults, and ends in one answer: what matters first, in
plain words, and what to do about it. No AI needed. It also lists the recalls
for that model and shows readings your dash may not, such as each tire's
pressure, where other owners have worked out how to ask. The next visit says
what is new and what is gone.

![Guided tests for holding 2,500 rpm, warm idle and key on with the engine off](screenshots/desktop-guided-tests.png)

**Only happens when it's warm?** Open **Guided tests** and choose **Warm idle**.
The app checks whether the engine is ready before taking its measurements.

**Every computer, not just the two the law covers.** A full scan sweeps every
diagnostic address your adapter can reach and asks whatever answers for its
faults. No AI is involved and nothing is spent. It tells a fault **failing
right now** from one merely **stored** from an earlier drive, which the
legislated services cannot tell you at all.

- **AI inspection.** One button. It decides which checks are worth running,
  runs them and writes [a report like the one above](#ai-that-shows-its-receipts). Tell it whether you
  **own** the vehicle or are **thinking of buying it**, and the whole report
  changes.
- **Self-test results.** Your car grades its own emissions systems and reports
  the measured value *next to the limit it is judged by*. A catalyst reading
  0.58 against a 0.60 limit is passing, and about to stop. You see it months
  before it sets a code, with [the part lit up](#it-shows-you-the-part).
- **The used-car check.** Clearing trouble codes also resets every self-test,
  and they only finish again after 50 to 100 miles. No codes but unfinished
  self-tests means the car was very probably cleared shortly before you
  arrived. The app says so, with the honest caveat that a flat battery does
  the same thing.

### Understand

![Asking whether it is safe to drive home. The assistant asks which warning lights are lit before answering.](screenshots/ask.png)

**Ask it anything.** Plain questions, in your own words, with a photo or a
short video if that says it better. It reads whatever it
needs from the car to answer, shows you what it read, and asks you back when
the answer depends on something only you can see. A photo needs no car connected.
Every chat is kept with the car it is about, so you can pick it up later, on
the phone or the computer.

- **What changed since last time.** Every scan is kept, and two visits to the
  same vehicle can be compared: which faults appeared, which are gone, which
  readings moved.
- **Easy or Advanced.** One switch. Easy hides identifiers and hex. Neither
  hides the evidence link: a simpler screen is not allowed to be a less honest
  one.

### Change

![Changing a setting: the exact byte that would change, shown before and after, and a typed confirmation](screenshots/setting.png)

**One setting at a time, carefully.** Some things about a car are switched on
or off in its computers rather than repaired. The app shows the exact byte that
would change, checks its preconditions, makes you type a word, writes, and
reads the record back.

Today that means **two settings verified on one 2019 F-250** (door auto-lock,
and the double honk when you walk away), four more mapped and not yet verified,
and a practice setting on the virtual truck. It takes more than a cheap
adapter (see [Get started](../README.md#get-started)).

### Take it with you

- **Reports.** Copy the report as text or save it, source labels included, and
  export codes and live data as CSV.
- **Laptop and phone.** Connect both to a folder in your own Google Drive and
  they keep each other up to date: visits, facts and chats. Or export the
  database on one and import it on the other. Facts that disagree are both kept,
  sorted out by your AI model, and put to you when they contradict each other.
  See [SYNC.md](SYNC.md).
- **Android.** The same app on a phone, over Bluetooth. See
  [ANDROID.md](ANDROID.md).

---

## No car? Try it anyway

Virtual vehicles are built in. Connect → **Virtual vehicle**, then pick one.
Everything works: scans, live data, the assistant, the flight recorder.

```
f250         2019 F-250 diesel: 11-bit CAN, a second bus, five control modules
odyssey      2023 Honda Odyssey, petrol: 29-bit CAN
toyota       2004 Toyota, petrol: the K-line, from before CAN
```

Each runs a scenario, with realistic sensor behaviour over time:

```
healthy      warm engine, no codes, particulate filter loading normally
dpf-regen    filter regeneration in progress, exhaust temperatures elevated
bus-silent   the adapter works and the vehicle does not answer
parked       key on, engine off: the state a setting is changed in
driving      on the road, where the checkup leaves the adapter free
```

To follow the screenshots, choose **f250 → dpf-regen**. For the setting change,
choose **parked**. All the vehicle data shown here comes from the simulator.

> [!TIP]
> On Windows, launch `"WTFault Scanner.exe" --demo` to keep practice visits,
> profiles and model settings in a separate folder. Choose **Virtual vehicle**
> in the connection window. Launch normally to return to your own garage.

---

## Bring your own brain

There is no WTFault cloud and no WTFault account. The model is a setting, and
a hosted one is your choice, on your own key:

| | |
|---|---|
| **Anthropic** | strongest reasoning, pay per scan, your data leaves the machine |
| **Ollama** | runs on your own hardware: a GPU box on your network, or this laptop |
| **xAI** | Grok, same deal as Anthropic |
| **OpenRouter (free)** | free models with a free key and no GPU, 50 requests a day. They get busy, and whoever serves one may keep what it is sent |
| **Anything OpenAI-shaped** | point it at a URL |
| **Claude Code, Codex, Gemini CLI** | on the desktop, the agent you already have installed, on your own sign-in and no key. Its prompts go to its company |

Turn on the **Mechanic council** in Settings to have more than one of these
look at every answer in *Ask*. See [docs/MECHANIC-COUNCIL.md](MECHANIC-COUNCIL.md).

The tool layer is vendor-neutral JSON Schema, so switching from a hosted model
to a local one is a dropdown, not a rewrite. If you want a diagnostic tool
whose AI traffic never leaves your network, run Ollama on your own hardware.
Try that with a paid scan tool.

That is the AI. The app still checks GitHub for updates, and looks up a car the
first time you connect it, with the VIN's last six digits left off. Settings has
a switch for the look-ups. If you connect a Google Drive to
[share between your devices](SYNC.md), it goes to your own. The
[privacy policy](CODE_SIGNING.md#privacy-policy) lists every case.

---

## It gets smarter without a new version

Everything it knows about vehicles is **data, not code**: sensor scaling, code
descriptions, plain-language explanations, configurable settings. Add a profile
from the app, from a file or a URL, or drop one in the profiles folder. It
applies on the next connection. No rebuild, no update, no waiting for a vendor
to decide your car is worth supporting.

```yaml
signals:
  - id: fuel_injection_timing
    easy: "How early the diesel is squirted into the cylinder."
    technical: "Commanded start of injection relative to top dead centre."
```

That is also the honest answer to the manufacturer paywall. Nobody can
reverse-engineer four brands alone, but the method is mechanical (read the
configuration, change one setting with a known-good tool, read it again, diff)
and a hundred owners can. Everything loaded this way is labelled on screen with
the file it came from, so a wrong mapping is traceable to whoever supplied it.

---

## What it will not do

Not a limitation to work around. A design decision:

- **Nothing in the braking, steering or throttle path.** Refused by risk class,
  permanently, whatever evidence exists. A tool you run in your own driveway on
  a vehicle you then drive on a road should not change how it stops.
- **Nothing to do with immobilisers or keys, and no writing of firmware.** It
  sends no security key and contains no algorithm to make one. It can read
  which software a module says it runs ([docs/CALIBRATION.md](CALIBRATION.md));
  it never programs or flashes one.
- **Nothing that defeats an emissions control.** Illegal in most places, and
  refused with a reason rather than silently missing.
- **No invented repair costs.** Ranges only, always labelled as the model's
  general knowledge, never as a quote.

---

## Where it stands

Working, on real vehicles, and unfinished. Both halves are true.

**Run on real hardware:** five vehicles (two 2019 F-250s, a 2012 F-250, a 2023
Honda Odyssey and a 2016 Mazda3), three adapters and a Pixel 9. 11-bit and
29-bit CAN. Both CAN buses, given an adapter that reaches the second: the same
F-250 answers with 7 modules on the legislated bus and 29 more on the other.

**Know before you rely on it:**

- **It asks in the public standards, OBD-II and UDS, which is why the asking
  works across makes.** What an answer *means* in detail is per-manufacturer
  data, and the app has it for few vehicles so far. On an unfamiliar car,
  expect some modules listed by address and some codes with no description. It
  will say which.
- **Units on self-test values are a best guess** and labelled as one. Pass,
  fail and margin are exact regardless.
- **Vehicles from before CAN have only met the simulator.**
- **RAM 2018 and newer** put a security gateway between the port and the bus.
  No standards-based tool reaches past it, this one included.

[`STATUS.md`](../STATUS.md) is the unvarnished version: what real sessions
showed, including the day it turned out to be a Ford-only scanner and nobody
knew.
