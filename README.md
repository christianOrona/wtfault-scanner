<div align="center">

<img src="docs/screenshots/icon-small.png" alt="WTFault Scanner" width="110">

# WTFault Scanner

### *Just ask your car what the fuck is wrong.*

A free, open-source car scanner for **Windows and Android**.<br>
It asks every computer it can reach in your car, tells you what matters in plain English, and shows the proof.

[![Download](https://img.shields.io/badge/Download-Windows%20%2B%20Android-2ea44f?style=for-the-badge)](https://github.com/christianOrona/wtfault-scanner/releases/latest)
[![Try it without a car](https://img.shields.io/badge/No%20car%3F-try%20it%20anyway-1f6feb?style=for-the-badge)](#no-car-try-it-anyway)

https://github.com/user-attachments/assets/21eae0df-2827-42c1-aaa1-b24b397f2591

[![CI](https://github.com/christianOrona/wtfault-scanner/actions/workflows/check.yml/badge.svg)](https://github.com/christianOrona/wtfault-scanner/actions/workflows/check.yml)
[![release](https://img.shields.io/github/v/release/christianOrona/wtfault-scanner?include_prereleases&sort=semver)](https://github.com/christianOrona/wtfault-scanner/releases)
[![licence](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue)](#licence)
[![XERJ Corpus Hub contributor](https://hub.xerj.org/contributors/christianOrona/badge.svg)](https://hub.xerj.org/contributors/christianOrona)

</div>

## Plug in. Get an answer.

| It checks the car by itself | Show it a photo | Watch it live |
|:---:|:---:|:---:|
| <img src="docs/screenshots/phone/check.png" alt="The checkup of a 2019 Ford F-250: five active problems, the worst first, and a What to do button" width="250"> | <img src="docs/screenshots/phone/ask.png" alt="A photo of a check engine light sent to the mechanic, who says it is solid rather than flashing, so driving home is fine" width="250"> | <img src="docs/screenshots/phone/live-running.png" alt="Four live gauges on a phone: engine speed, road speed, coolant and load" width="250"> |

- 🔌 **One answer, no AI needed.** Every computer's faults, worst first, and what to do next.
- 📸 **Ask your mechanic.** In your own words, with a photo or a short video. It reads the car to answer, and remembers the chat.
- 🔦 **See where to look.** The part lights up inside a vehicle shaped like yours.
- 📊 **Your own gauges.** A dashboard for each car, for the daily drive or for towing.
- 🔁 **Phone and computer in step.** Through your own Google Drive. No account with us.
- 🔧 **Change a setting, carefully.** It shows the exact byte, makes you confirm, and reads it back. Proven on a 2019 F-250.

<div align="center">
<img src="docs/screenshots/hologram-shapes.gif" alt="A car, an SUV, a pickup and a van drawn in light, each with a different part glowing: a catalytic converter, an ignition coil, a fuel cap and a battery" width="720">
</div>

**[Take the full tour →](docs/TOUR.md)**

## AI that shows its receipts

An AI can be wrong. This one can't pass off a guess as something your car said:

```
measured        read from YOUR car just now, one click from the raw bytes
code catalog    the standard description of the code
AI knowledge    the model's own opinion, and labelled as one
```

**Bring your own brain.** Your own graphics card through Ollama, a free model through OpenRouter, Claude, Grok, or
anything OpenAI-shaped. Run it at home and nothing you ask leaves your house.

## No car? Try it anyway

A virtual F-250, Honda Odyssey and Toyota are built in, faults included. Pick **Virtual vehicle** when you connect.

## Get started

1. **[Download it](https://github.com/christianOrona/wtfault-scanner/releases/latest).** `-setup.exe` for Windows, `.apk` for Android. It does not come from an app store, so both will ask if you are sure.
2. **Plug in an adapter.** Any ELM327 reads codes and live data. An OBDLink MX+ also reaches the second network and can change settings.
3. **Connect.** The checkup starts by itself. Add an AI model in **Settings** when you want one.

**Works across makes**, because it asks in the standards cars share. Run so far on Ford, Honda and Mazda,
and [`STATUS.md`](STATUS.md) says exactly what each one showed.

**It never touches** brakes, steering, throttle, keys or emissions controls. [Why, and how that is enforced](docs/SAFETY.md).

## Join in

[Documentation](docs/README.md) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Privacy](docs/CODE_SIGNING.md#privacy-policy) · [Credits](docs/CREDITS.md)

A recording from your car is the most useful thing you can send. To build it yourself:

```bash
git clone https://github.com/christianOrona/wtfault-scanner.git
cd wtfault-scanner/apps/desktop && npm install && npm run tauri:build
```

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. Contributions are accepted under both.
Community signal data is from [OBDb](https://github.com/OBDb), under CC BY-SA 4.0.

It talks to a real vehicle: use it on one you own or may work on, and not while driving. There is no warranty.
