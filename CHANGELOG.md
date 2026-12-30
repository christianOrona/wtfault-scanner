# Changelog

Notable changes, newest first. Versions follow [semantic versioning](https://semver.org),
with the caveat that everything below 1.0 is allowed to move.

## [Unreleased]

### Changed

- **Windows updates have to be signed by this project.** The app installs an
  update by itself only if it carries a signature made with a key that is not on
  the download page, so somebody who got into that page could not send you a
  fake one.
- **Only Claude Code, Codex and Gemini can be started as a local AI**, from the
  folders they install into or a folder on PATH. A path in *Settings* that points
  at anything else is refused.

### Fixed

- **Live readings stop when the adapter disconnects.** After you switched the
  engine off and the Bluetooth adapter went to sleep, they kept asking twice a
  second for as long as the screen was open, and filled the recording with
  failed reads. Now they stop, and the screen says the connection was lost.

## [0.9.1] — 2026-12-24

You can send a problem report without setting anything up, and your assistant has
to look before it says your car is safe.

### Added

- **Send a problem report with one button.** *Send* used to be hidden until you
  typed in an address. Now it goes to the project's own server, and the button
  says so. Nothing is ever sent by itself. You see the exact text first, with
  VINs and your name taken out unless you choose to leave them in. A session you
  send always has its VIN replaced. *Settings* → *Sending what you share* takes
  another address if you would rather use your own.

### Changed

- **"It is safe to drive" has to be read from the car.** The assistant could say
  so, or that your brakes are fine, because a note in an imported file said it.
  Now an answer like that is sent back unless the brake, steering and airbag
  computers were scanned for it and agree. If it still says so, the app warns you
  above the answer.
- **Files from other people cannot give your assistant orders.** Notes, names and
  descriptions written to an AI are kept from it, along with characters you
  cannot see.

## [0.9.0] — 2026-12-24

Plug in and the app checks the car by itself. It ends in one answer and one
thing to do next, with no AI set up and no tab to pick. Show your mechanic a
photo and pick the chat up again later. Connect your Google Drive and your
phone and computer know the same.

**Update every device you use.** An older version cannot read what this one
syncs. It leaves those files alone, and reads them once it is updated.

### Added

- **Show your mechanic a photo or a short video.** *Ask* has a camera button:
  take a photo, record up to 15 seconds, or choose one from your phone. It works
  with no car connected, from the Connect screen too. A video is sent as 8 still
  pictures, without sound. What the assistant sees is its opinion and is never
  recorded as something the car reported. Where a picture was taken is removed
  before it is sent, and the first time, the app says where it is going.
  Automatic picks a free model that can see, and a model that cannot says so.
- **Your chats are kept.** They used to be gone when the app closed or the car
  was disconnected. *Past chats* lists them, this car's first: open one, go on
  with it, or delete it for good. They follow you to your other devices when
  sync is on. Photos are not kept, and a chat about one car cannot go on with
  another connected.
- **Reply, edit, resend, copy and stop in *Ask*.** Reply says which answer you
  mean. Editing or resending a question replaces it and what came after it, so
  the assistant stops reading a wrong turn, and *Undo* brings that back. A
  question that failed or was stopped has *Try again*. Stop ends the asking,
  not only the waiting, and lets a read of the car finish first.
- **A checkup that runs when you connect.** It names your car, asks every
  computer for its faults, and says what matters first, what it means and what
  to do. You can stop it. It asks every computer once a week and not while you
  are driving, so live data is free for the drive. The next visit says what is
  new and what is gone.
- **Your car is looked up by itself.** You get the exact model, engine and
  drive instead of "Ford Motor Company (US, truck)", everywhere the car is
  named. The VIN goes out without its last six digits, so it does not say which
  car it is. Settings has a switch to turn this off.
- **Readings other owners worked out are on screen**: each tire's pressure, the
  odometer, transmission and oil temperature, battery charge and range, where
  your car answers. They used to be fetched and shown nowhere.
- **Your phone and computer can know the same.** *Settings* → *Your devices* →
  *Connect Google Drive* shares everything the app has recorded through a
  WTFault folder in your own Drive: what each car taught, checkups, names,
  dashboards and every drive. It is off until you connect, VINs are included,
  and API keys are never sent.
- **No fact about a car is lost any more.** A newer one used to erase the older
  one, so a weak adapter that reached 12 modules replaced a scan that had found
  40. Every fact is now kept, with when and on which device it was seen. The
  fuller scan stays on screen, and *Garage* → *What it taught* shows what is
  kept behind each, and why.
- **Your AI model sorts out facts that differ**, and asks you about real
  contradictions. It says how recorded facts fit together and cannot add,
  change or delete one. Undo takes back anything it decided.
- **Recalls for your model**, from NHTSA, with a link to check your own VIN.
- **Share the result as a picture.** It has no VIN, mileage, date or place.
- **Choose where the app sends what you share.** *Settings* → *Sending what
  you share* has a box for the address of a report endpoint. A saved address
  overrides the runtime and build defaults. Without any of these addresses,
  Send buttons stay hidden. `docs/REPORTS.md` says how to run an endpoint
  of your own.
- **Send a whole session.** *Sessions* → a session → *Send transcript* posts
  the session's replay transcript to that address: every command and reply,
  with the VIN replaced. A scan, a recorded drive and the module map made
  from them are all that one file. The report endpoint takes it at
  `POST /v1/transcripts`, up to 8 MiB, and keeps it as a file that replays.
- **Send reports to a computer on your own network.** *Allow an address on my
  own network without HTTPS* accepts an address such as
  `http://192.168.1.50:8790`. It is off unless you turn it on, and the screen
  says what it costs: the report is not encrypted on the way, and it only
  arrives while you are on that network.
- **Fault codes say how the part failed.** The last two digits of a code like
  `C1001-78` mean the same thing on most makes, so a code with no description
  still says "alignment or adjustment incorrect", "circuit open" or "expected
  message missing", in the full scan, the CSV and what the assistant reads.
- **Fourteen more Ford modules have names**, among them the parking camera,
  gateway, blind spot, trailer, parking aid and transfer case modules. Read
  from the part numbers a 2019 F-250 reports; five of its modules that public
  lists do not settle keep their address.

### Changed

- **The weekly check of every computer is about four times faster**, from the
  second one on. The first visit searches the whole car. After that the app asks
  the computers it knows are there, and searches again every 90 days, when you
  press *Check every computer again*, or when many of them are quiet. On a 2019
  F-250 the search was 100 of 164 seconds. One that does not answer is named.
- **A sent or exported session explains itself.** It says which car and adapter,
  whether the engine was running, what was found, and when each question was
  asked and how long the answer took. It includes the date of the visit. The VIN
  is replaced as before, and nothing you typed is in it.
- **Whether a module accepts changes counts only when this device measured it.**
  A database imported from another device used to carry that over. Ask the
  module once on each device.
- **Codes no longer says "nothing has gone wrong" about one computer.** It says
  how many computers the car has and offers the whole list.
- **The AI report is an extra, not the way in.** With no AI set up, the first
  screen used to say "No model is set up yet" and offer Settings.
- **The report endpoint is ready to face the internet.** It has a ceiling on
  everything it keeps, takes a few uploads at a time with a time limit on each,
  counts IPv6 senders by network, and can refuse plain HTTP (`--https-only`).

### Fixed

- **Android: the app no longer gets stuck on "Webpage not available".** Opened
  just as the phone went to sleep, it stayed there until it was closed. It now
  loads the page again by itself.
- **A slow free model no longer holds up the answer.** Automatic waited up to 10
  minutes for one model, and a connection that dropped meanwhile ended the
  question. After 30 seconds it now asks the next model as well and takes the
  first answer, a dropped connection moves on to the next, and the message says
  what happened.
- **Community readings that share a reply are read properly.** Most of those for
  Honda and Toyota came out as 0 or 1, or were sent to an address nobody has.
- **An old note is no longer called confirmed** when one computer is read on its
  own; the car says which faults are happening now, and that is kept.
- **A newer set of community readings is picked up.** Once a set was kept it was
  never asked for again, and a new one waited for a restart.
- **Inspections stopped refusing real codes.** Any code from the full scan was
  treated as one the assistant had made up, so a report that cited one was sent
  back until the run was out of steps, and the last draft went through
  unchecked.
- **A diesel's emissions monitors are described as a diesel's.** The assistant
  was given the petrol names, and reported healthy oxygen sensors on a truck
  whose monitors are for the particulate filter and NOx system.
- **A report copied or saved by an owner is written for an owner.** It was
  always headed "Pre-purchase inspection" with a buyer's verdict, whatever
  Settings said. The assistant is also sent back once if it advises an owner on
  buying, or gives its explanation again as evidence.
- **The phone's Connect screen tells an adapter from headphones.** Every paired
  Bluetooth device said "likely OBD", and the first was picked for you. Only a
  device named like an adapter says so now, those come first, and if there is
  none you pick. The row you picked is highlighted again.

## [0.8.0] — 2026-12-17

The phone is now a scanner you can take on a drive. It has a layout made for
a phone, keeps reading when you switch to a map, and can put your readings on
the car's own screen through Android Auto. Each car you connect gets a card in
the Garage with its own dashboard, and any fault code is one tap from a
conversation with your mechanic.

If you are on 0.7.2, this also brings everything listed under 0.7.3 below,
which was never published on its own: the Mazda as-built import, every
wide-range oxygen sensor, and your FORScan notes beside the settings.

### Added

- **Ask your mechanic.** Every fault code has a button that opens Ask with the
  code, what it means, where the part is and the freeze frame already written
  out, so the next question is one tap. A list of codes has one button for all
  of them, because several codes are often one problem.
- **Garage.** Every car the app has connected to, one card each: its name, its
  visits, its last codes and how much was learned about it. Give a car a name.
  An old car that cannot report its VIN starts a new nameless car on every
  visit; say which of your cars it was and its visits move there.
- **Arrange the Live dashboard, per car.** Order the readings, show each as a
  number, a bar or a trend, make one wide, and set a limit to warn above or
  below. Saved for each car and brought back next time.
- **Android Auto (sideloaded).** The car screen shows the dashboard readings
  you marked for it and the engine's fault codes, read through the phone app.
  It cannot go on Google Play: a scanner is not a kind of app Android Auto
  accepts there, and Android Auto hides apps that did not come from Play.
  docs/ANDROID.md says how to install it from a computer so the car lists it.

### Changed

- **A phone layout on Android, not the desktop squeezed.** A bottom bar
  (Check, Codes, Live, Ask, More), one main button per screen within reach of
  your thumb, live readings as large tiles, and Back that closes the top sheet
  before it leaves the app. The page stays clear of the clock, the gesture bar
  and the keyboard. The desktop is unchanged.

- **A new app icon** that survives Android's round crop: the wrench-bot's face
  on the logo's navy, without the words that were too small to read.

### Fixed

- **Live data on a phone stopped when the app left the screen.** Android froze
  the app within a minute of switching to a map or the screen locking, and a
  71-minute drive kept only 33 minutes of readings. While an adapter is
  connected the app now shows a notification and keeps reading.
- **Trend charts showed negative numbers for readings that cannot be
  negative.** Slowing to a stop put about −15 on a speed chart's axis. A
  reading that never goes below zero now gets an axis that starts at zero.

## [0.7.3] — 2026-12-11

Mazda owners can import their as-built file: the manufacturer's record of how
the car's modules were set up at the factory. Your FORScan notes can sit
beside the settings they describe, more of your engine's sensors are read, and
the VIN no longer reaches a hosted model by way of a tool result.

### Added

- **As-built import on a Mazda.** A Mazda's file comes in the same format as
  Ford's, and the app used to refuse it on anything that was not a Ford. It is
  checked against your VIN before anything is kept, and it stays on your
  computer. One thing is not confirmed on a Mazda yet: that the file's
  sections line up with the settings the car reports live. The app says so,
  and *compare to factory*, run while connected, checks it on your car.
- **Every wide-range oxygen sensor the standard defines.** Sensors 1 to 8 are
  read as voltage and air-fuel ratio (PIDs 24 to 2B) or as current and air-fuel
  ratio (PIDs 34 to 3B), whichever the engine lists. Only 24 and 28 were read
  before. None has been read on a vehicle yet, and each says so.

- **Your FORScan notes, beside the setting they describe.** As-built notes you
  have read in the FORScan community can go in `catalog/forscan/` in the
  profiles folder. Each setting's details then show what your notes say about
  it, labelled as a community claim. They stay on your computer: they never
  ship with the app and nothing you share carries them.
- **Which self-checks finished on this drive.** PID 41 is read: the same
  monitors as the readiness reading, for the current drive cycle rather than
  since the codes were cleared. The 2023 Odyssey lists it; not yet read on a
  vehicle.

### Changed

- **On a Mazda, the as-built card no longer offers Ford's download page.**
- **Sharing what your vehicle taught leaves out what is already known.** A
  finding the app's own catalogue or your FORScan notes already record for
  your model is no longer offered, and the panel lists what was left out and
  why. A finding that something does not work is always offered, and says
  which source it contradicts.

### Fixed

- **The VIN no longer reaches a hosted model through a tool result.** With
  the privacy setting on its default, the VIN was kept out of the prompt but
  went out anyway as the answer to "identify the vehicle", to OpenRouter,
  Anthropic and xAI alike. Every tool result is now cleaned of it, and of its
  serial half, before a model outside your network sees it. The maker, model
  year and region still go.
- **OpenRouter keeps free models that are due to retire** until the day they
  go, instead of dropping them as soon as a date is announced.
- **A free model OpenRouter has withdrawn** within the hour the model list is
  kept no longer ends the inspection. The next one is tried, and the withdrawn
  one is not offered again.

## [0.7.2] — 2026-11-24

*Ask* can now use the AI agents already on your computer, Claude Code, Codex
and Gemini CLI, on your own sign-in and with no API key. And you can have more
than one of them look at the same question: a Mechanic council where the model
in use reads the vehicle, the others give their view, and you see the merged
answer.

### Added

- **Use the agents already on your computer.** Settings now lists Claude Code,
  Codex and Gemini CLI when they are installed, each one tap from being the
  model. They run with your own sign-in, so no API key is needed. Their own
  tools are switched off: the app still does every read of the vehicle itself,
  through the same safety checks as any other model.
- **Mechanic council.** Tick other models in Settings and every answer in
  *Ask* gets their second opinion. The model in use reads the vehicle, the
  others give their view of the same readings, and the answer you see is the
  merged one. What each said is one click away under the answer. Inspection
  reports are unchanged and still use one model.

## [0.7.1] — 2026-10-13

When the app tells you a part is failing, it now shows you the part. A vehicle
like yours turns on the screen with the area to look in lit up, the part is
labelled, and underneath is what that kind of part looks like and where to find
it. It is a typical vehicle and a typical place, and it says so: nobody has
measured where the part is on yours.

Also in this release: the names beside your car's self-tests were wrong for
most of them, and are right now.

### Added

- **See what the part is and where to look.** When the app says something is
  failing or close to it, it now draws a vehicle like yours, turning slowly,
  with the part of it to look in lit up and the part labelled. Under it are a
  drawing of that kind of part, what it looks like in plain words, and where
  to look for it. It appears under the codes on *Codes*, beside a self-test
  that is failing or wearing out, on each fault in a *Full scan*, and on each
  finding in an AI inspection, and the saved report says it in words.
- **A car, an SUV, a pickup or a van.** Pick the one nearest yours and it is
  remembered. Each has its engine, gearbox, exhaust, fuel tank, battery and
  brakes inside it, and you can drag it round to look from any side. On a
  computer that cannot draw it, a flat outline is shown instead.
- **Seventeen kinds of part,** among them oxygen sensors, the catalytic
  converter, the particulate filter, the EGR valve, ignition coils, injectors,
  the thermostat, the turbocharger, the fuel vapour system and the fuel cap.
  A code that could be several parts, such as a misfire, shows the area and
  no part.
- **What it is not.** The drawing is a typical part, and the area is where
  that kind of part is on any vehicle. Nobody has measured where it is on
  yours, and the line under the picture says so. The AI is never asked where
  a part is: the app reads that from the code.

### Fixed

- **Live data no longer has a strip blinking above it.** The strip that says
  what the car is being asked appeared for every reading, twice a second, and
  pushed the page down each time. It now waits a second, which is when
  somebody starts to wonder.
- **A fault from a body or chassis module is now placed.** The outline was
  never offered for a fault found by the full scan, whatever it was.
- **An oxygen sensor heater fault points at the exhaust,** where the sensor
  is. It pointed under the bonnet.

- **Self-tests are called what they are.** The table that names each of the
  car's self-tests was wrong for most of them: a petrol Honda's fuel system
  tests were shown as diesel NOx tests, a fuel vapour leak check as valve
  timing, and an oxygen sensor heater as purge flow. Whether a test passed, and
  how close it was to its limit, were always right; the name beside it often
  was not. The names now follow the standard, and oxygen sensor heaters,
  valve timing, secondary air and banks 3 and 4 are named where they were
  listed by number.

## [0.7.0] — 2026-10-12

Two things. The app is harder to make do something you did not ask for, and it
understands a car that is not a Ford better than it did.

Changing a setting or clearing codes now takes an approval the app itself
issues for that one change, a signal file from the community can only ever
describe a read, and the app answers this computer and nothing else. A 2023
Honda Odyssey had its first real scan, and what that found is fixed: a minute
lost on a bus the car does not have, and a coolant temperature that was there
all along on a reading the app never asked for. The app also reads which
software a module runs, and can tell you whether a file you have is that
software.

The newer readings are marked unverified until they have been checked on a
car, and the Odyssey fixes have only met the virtual one. If you call the
local API yourself, the four routes that change a vehicle take an `approval`
where they took a `confirmation`; `docs/API.md` has the new shapes.

### Added

- **See which software a module runs.** *Inspect* has a *Software on this
  module* card: the calibration identification and its checksum, and any part,
  hardware and software numbers the module will give, each with a link to the
  reply it was read from. What the module did not give is listed with why: it
  has none, it refused, it did not answer, or nothing asks for it.
- **Check whether a file is that software.** *Find calibration file* looks
  through the calibration files on your computer and says whether one is the
  module's calibration: exact, partial, conflicting, not, or cannot tell, with
  every comparison shown. A file's name alone is never enough for exact. The
  app downloads no calibration files and never writes one to a vehicle;
  `docs/CALIBRATION.md` has the whole of it.
- **Every match says whose word it is.** A result shows what the match rests
  on (what you declared, the file's own header, or only its name), and
  separately that who made the file is not established. Nothing you can type
  about a file makes the app call it the manufacturer's.
- **Add a calibration file you have.** *Add a file you have* copies a file
  into your calibration folder and looks again.
- **Ask the assistant about calibration files.** The model in *Ask* can look
  for a module's calibration file itself. It runs the same search as the
  button and cannot download anything.
- **Packed Honda files are read as what they are.** A `.rwd.gz` is gzip
  holding an RWD package, and both layers are checked. The package's header is
  read; the software inside is not. If the module's identifier is written in
  the header, the result says so. No real Honda file has been tried.
- **Honda's service tool folder is searched when it is installed.** Only the
  files named like the module's own calibration are opened, and nothing there
  is changed.
- **One full scan, used everywhere.** The AI inspection reads the full scan
  you already ran instead of running its own, for half an hour or until codes
  are cleared, and says that it did. A scan the inspection ran shows on the
  *Full scan* tab without pressing anything. Pressing *Scan again* always
  scans.
- **Add settings for a car from the app.** *Settings on the car* has *Add a
  profile file*: it shows what the file would add, then adds it. A profile, or
  a file you put in the profiles folder yourself (*Check the folder again*),
  now applies the next time you connect. It used to need the app restarted,
  and no screen offered the import at all.
- **Coolant temperature, intake air temperature, air flow and the odometer on
  newer cars.** Some engines, a 2023 Honda Odyssey among them, report these
  only on newer PIDs. They are read now, marked unverified until checked
  against a car.
- **Those readings are used wherever the older ones were asked for.** *Warm
  idle* waits on coolant temperature, and on such an engine it could never see
  one. A guided test, the assistant and the live dashboard now read each from
  the PID the engine has it on, and say which they read.
- **A second coolant or air flow sensor, when the engine has one.** The newer
  PIDs say which of their sensors are fitted. A second one is shown, and one
  that is not fitted is no longer at risk of reading as -40 degrees.
- **More readings on newer petrol engines.** Wide-range oxygen sensor voltage
  and fuel mixture (lambda), fuel tank vapour pressure, the correction from
  the oxygen sensor after the catalytic converter, and engine friction. All
  marked unverified: no car has been asked for them yet.

### Changed

- **Changing a setting or clearing codes takes an approval the app issues,
  not a sentence the caller sends.** `POST /approvals` asks for one, for one
  specific change. The change is then sent with its id and the word that was
  typed, and the core checks both: that it is the right word, that the approval
  is for exactly this setting and value or this module, that it has not been
  used, and that it is recent. The `confirmation` field on
  `/features/{id}/apply`, both `write-gate` routes and `/dtcs/clear` is gone,
  and so are `initiator` and `confirmation` on `/tools/{name}`. Nothing changes
  on screen: the same word is typed in the same place. `docs/API.md` has the
  new shapes.
- **The API answers this computer only.** A request whose `Host` or `Origin` is
  not this machine is refused, the live-data and recorder streams included, so
  a web page open in a browser cannot call it.

### Fixed

- **A community signal file could make a read send a write.** A signal set
  says which service each signal is read with, and that was sent exactly as
  written. A file that named a write, a reset or a clear there would have had
  it sent when the assistant asked to read that signal, with no confirmation
  and recorded as a read. The signal set shipped with the app never did. A
  signal set can now only describe reads, and nothing that is not a read
  leaves for the vehicle without the safety gate's authorization for exactly
  that.
- **A change that could not be checked is no longer reported as one that
  failed, or as one that did nothing.** When the module accepted a write and
  then did not answer the read that checks it, the result was a bare read
  error. When its answer to the write was lost, or was only "still working on
  it", the result said the module had not accepted the write, on a record that
  had changed. And a record that came back as neither the old value nor the new
  one was shown as "already set". The record is now read to settle each of
  these, and what cannot be settled says that it is not known.
- **A note typed into a vehicle's knowledge is no longer filed as a
  measurement.** One recorded through the API was stored as measured this
  session, and one such note about a module was enough to have it treated as
  measured accepting changes. It is stored as a person's statement, the
  assistant is told which lines those are, and only the app's own measurement
  counts for a module.
- **The recorder shows a refused operation at its real level.** A refused
  *clear codes*, which is L1, was written down as L2. The level now comes from
  the same place the gate decides from.
- **No spelling of a caller's name gets a model past the gate.** The rule that a
  model may not change a vehicle matched `agent:` at the start of a name, so
  `Agent:` did not match. Anything that is not a person is refused.
- **Ask no longer says the engine has no faults without reading its codes.**
  Asked whether a truck was safe to drive, the assistant read only the full
  scan and answered that there was nothing in the engine module. The engine
  had three codes. The full scan reads each module's own fault memory and not
  the trouble codes a code reader shows, and nothing in its result said so. It
  says so now, module by module. An answer that says "no faults" when the
  trouble codes were not read for it is also held back until they are, and if
  the model says it again anyway the answer opens with a note that they were
  not read.
- **The Full scan screen no longer calls an engine clean because its fault
  list is empty.** The same truck's engine module was listed as "answered, no
  faults stored", and a scan that found nothing said "all clear". A module
  that may keep trouble codes now says that this scan does not read them,
  with a *Read its codes* button that opens *Codes* on that module. "All
  clear" is kept for a scan that left nothing unread. The note at the top of
  the scan says the same in plain language.
- **A file declared to be two calibrations is no longer an exact match.** If
  one of the two was the module's, the file was called exact. It is now
  *conflicting evidence* and is not judged either way.
- **A file that is not what it says shows that beside its match.** *File NOT
  valid* used to sit under the comparison table, below a green *Exact match*.
- **A search that could not look everywhere says so.** A source that failed is
  reported as not searched, and the result is marked incomplete. It used to
  read as searched.
- **A module asked alone for its calibration is asked the legislated way if it
  stays silent.** A module is only obliged to answer when every module is
  asked at once, which is the only way the Odyssey has been asked so far. One
  that answers only that way would have been reported as "did not answer".
- **A scan no longer spends a minute on a bus the car does not have.** On a
  vehicle with nothing on the second bus, every request there went
  unacknowledged and the scan asked all 255 addresses anyway. It stops after
  three.
- **The Full scan screen keeps its result when you look at another tab.** It
  used to forget the scan was running and offer to start another.
- **A module with a long fault list is given time to send it.** The full scan
  cut one off at about a second.
- **The readiness card no longer blames the car for being asked too early.**
- **Links in the About box open your browser.** They used to ask for
  clipboard permission and copy the address.
- **The AI inspection says that it spends AI requests,** and the full scan
  says that it does not. They were both called "Full".

## [0.6.0] — 2026-10-04

The scanner now runs on an Android phone, so the thing that goes to the car
can be the thing in your pocket, and what the phone records there can be
brought back to the laptop as part of the same vehicle's history. It also
reads vehicles from before CAN, walks you through tests that need the engine
in a particular state, and can use a free AI model.

The Android app has run in an emulator against the virtual vehicle. It has not
yet been connected to a real adapter, and the share sheet, the import and the
screen staying on have not been tried on a phone at all. If you try any of
them, an issue saying what happened is the most useful thing you can send.

### Added

- **Get a session off the phone.** *Sessions* has *Export database*: one file
  with everything recorded, which another install opens as it is. A session
  has *Export transcript*: its exchanges with the VIN replaced. On Android
  both open the share sheet, as every other export button now does: a phone
  has no Downloads folder for them to write to.
- **Bring another device's sessions in.** *Sessions* → *Import database* takes
  a database export and merges it: its sessions are filed under the same
  vehicle by VIN, so what the phone saw counts toward what the laptop knows
  about the truck. It shows what it would add first, never replaces anything
  with something older, and adds nothing when the same file is imported twice.
- **The phone's screen stays on while an adapter is connected**, so a scan or
  a recording is not ended by the screen locking.

- **Oxygen sensor voltages.** The narrowband sensors nearly every petrol engine
  from before wideband sensors reports (PIDs 14 to 1B) are read as volts, with
  an explanation of what a healthy one does.
- **Ten more standard readings**: evaporative purge, three more catalyst
  temperatures, time run with the warning lamp on, time since the codes were
  cleared (useful on a car you are buying), ethanol percentage, absolute fuel
  rail pressure, hybrid battery charge and injection timing.

- **Pick the virtual vehicle when connecting.** The Connect dialog offers the
  2019 F-250, the 2023 Odyssey and the 2004 Toyota, so the app can be tried on
  another make, or a car from before CAN, without the command line.

- **A third simulated vehicle, from before CAN.** `aim-api --simulator
  --vehicle toyota` is a 2004 Toyota on the K-line (ISO 9141-2).

- **See what a module answers.** *Inspect* has a *Probe* button for the
  selected module: which diagnostic sessions it grants, whether it offers
  security access, and which standard identifiers it holds, range by range.
  It only reads. A range it skips says why, for example Ford's configuration
  range on a car that is not a Ford.
- **The quick checks work without an AI model.** Readiness, self-test results
  and the new probe are reads the app does itself; *Inspect* used to hide them
  until a model was set up.
- **`docs/AT-THE-CAR.md`**: what is still open that needs a vehicle, as steps.
  `scripts/dev-core.ps1 -Db <file>` runs the core on a database of its own,
  for measuring a cold start without touching the real one.

- **A second simulated vehicle.** `aim-api --simulator --vehicle odyssey` is
  a petrol Honda on 29-bit CAN, so a change can be seen against something
  other than the Ford diesel it was built on.
- **Send a problem report.** In a build given a report address, the problem
  report has a **Send** button that posts exactly the text on screen. VINs and
  your user name are left out of it by default, and the screen says what was
  taken out. If it cannot be sent, copy and save work as before. The
  receiving endpoint is in `apps/report-endpoint`; see `docs/REPORTS.md`.
- **Share what a vehicle taught.** The findings panel under *Settings on the
  car* can assemble everything measured on this vehicle, named by make, model
  and year and never by VIN, to copy or send the same way.
- **A Guided tests tab.** Pick a test such as *Hold 2500 rpm* or *Warm idle*;
  it reads the car to see whether it is in the state the test needs, tells you
  the one thing to do next, can keep checking while you do it, and measures
  only once the car says the state holds. A test that does not apply to your
  engine says so and asks nothing.
- **The assistant can walk you through a guided test.** It can check whether
  the vehicle is in the state a test needs (holding 2500 rpm, warm idle, key
  on with the engine off), tell you the one thing to do next, and take the
  measurement once the vehicle, not your word, says the state holds. Tests that
  do not apply to your engine are not offered.
- **Security gateways are named.** A vehicle listed as having one (FCA /
  Stellantis from model year 2018) is told so when it is identified: reading
  works, changing configuration is expected to be refused, and access comes
  from the manufacturer's own authentication, which this app does not have and
  will not imitate. A write plan on such a vehicle says *Gateway access
  required* unless the module was measured accepting writes anyway.
- **An Android app.** The same scanner runs on an Android phone, so the thing
  that goes to the car can be the thing in your pocket. Pair the ELM327 in
  Android's Bluetooth settings, install the `.apk` from the release, and pick
  the adapter by name. Everything the desktop does, the phone does, including
  the virtual vehicle. The Bluetooth link has not yet been used with a real
  adapter; see `docs/ANDROID.md`.
- **Free AI, no GPU: OpenRouter.** Add OpenRouter as the model provider with a
  free key and leave the model on *Automatic*. The assistant uses the newest
  free model that can use its tools, and moves to the next one when that one is
  busy or withdrawn. Free models allow 50 requests a day (an inspection takes
  10–30); when they run out the app says so once, with when they come back.
  Whoever serves a free model may keep what it is sent, so the VIN is withheld
  by default.
- **The interface fits a phone.** Below 760 px wide it stacks instead of
  squeezing, and wide tables scroll inside their own box.

### Fixed

- **A 1996 or 1997 vehicle is no longer dated 2026 or 2027.** The model-year
  letter repeats every 30 years. For North American VINs, a digit in position
  7 now places the vehicle before 2010, as the US and Canadian VIN rules
  provide.

- **Clearing one module's codes never clears them all by surprise.** Where a
  module cannot be asked on its own (on older vehicles, or when its address
  is not known), clearing it used to send the clear to every module. It is now
  refused, nothing is erased, and the dialog offers *Clear every module* as a
  separate choice.

- **Self-test results are not misread on older vehicles.** Before CAN,
  vehicles report self-test results in a different layout. Read as the CAN
  layout they would have shown test names and pass/fail verdicts that meant
  nothing. On those vehicles the screen now says the layout is not decoded.

- **Older vehicles get honest answers, not CAN ones.** On a pre-CAN vehicle
  (K-line or J1850), the full scan said "no module answered" right after two
  had. It now reads the fault codes of the modules that do answer, and says
  that is everything such a bus can reach. It also says it is not known
  whether a code is failing right now, rather than showing zero. The module
  probes say the bus does not carry them, and the bus is named as what it is
  (for example "K-line (pin 7)"), not as CAN at 500 kbit/s.

- **Older vehicles (before CAN, roughly pre-2008) are read correctly.** On
  J1850, ISO 9141 and KWP, every reply's checksum byte was being read as
  data, and replies longer than one frame (a VIN, a fault list) were joined
  wrongly. They now follow the published ELM327 and SAE J1979 frame format.
  Not yet checked against such a vehicle.

- **"Not now" no longer hides an update you already downloaded.** The banner
  shrinks to one quiet line saying a restart will finish installing it, with
  the install button, instead of disappearing until the next launch.

- **Clearing codes no longer reports a refusal as a clear.** A module that
  answered "no" to clearing (for example, "conditions not correct") was listed
  among the modules that cleared, and the screen said the codes were erased.
  Now only a module that says its codes are gone counts. One that refuses is
  named with its reason, and its codes are said to still be stored. One that
  accepted but had not finished is marked "not confirmed".

- On a vehicle the settings catalogue has nothing for, the settings screen
  says the catalogue is what is empty, not the vehicle. It also no longer
  calls every vehicle a truck.

- **Reading a freeze frame on a healthy car says none is stored.** It used to
  fail with "adapter answered 020200 with no_data", as if the adapter had
  broken. A module that answers with a causing code of 0000, which also means
  "nothing stored", is now read the same way instead of being shown as a
  frame for P0000.

- **An update is checked before it is kept.** A downloaded installer must hash
  to the SHA-256 its release states, in `SHA256SUMS.txt` and in GitHub's own
  record of the file, each where it is given; one that does not, or that
  nobody vouched for, is thrown away with the reason. Before this only its
  size was checked.

- On a vehicle that uses 29-bit addresses, like a 2023 Honda Odyssey, guided
  tests read the engine instead of waiting on a module that was not there, and
  a module found by the ordinary scan can be probed without a full scan first.
- Clearing the codes of a body module (one that does not speak the OBD-II
  services) works: it is cleared with UDS, on its own bus, instead of failing
  with "no data". It still needs your confirmation and the engine off.
- A full scan in which no module handed over its fault list no longer says
  *all clear*. It says nothing was read and shows the counts as unknown; when
  only some modules answered, *all clear* speaks only for those.
- A vehicle named by its brand in the online VIN lookup ("JEEP") and by its
  manufacturer in the VIN ("Stellantis / FCA US") is no longer shown with two
  disagreeing makes. Mazda and North American Honda VINs are now recognised.
- Comparing two scans no longer calls a fault *gone* when the later scan only
  got part of that module's fault list. It is shown as *not received*: whether
  it is still stored is not known.
- On a vehicle that is not a Ford, Lincoln or Mercury, the capability probe
  no longer sweeps Ford's configuration range (`DE00`-`DEFF`), 256 requests
  that could only come back empty. It says it skipped them and why. On a
  General Motors vehicle, a silent second bus now says that GM's second
  network is usually on pin 1, which this build does not try.
- A module whose fault list stops partway no longer loses all of it. The
  codes that arrived are shown, with a warning that the list was cut off and
  how much of it never came, instead of the module being reported as not
  answering.
- A guided procedure that means nothing on the engine in front of it is no
  longer started. On a diesel, *Warm idle* (which exists for fuel trims) says
  it does not apply instead of walking you to a warm engine and measuring
  nothing, and *Hold 2500 rpm* no longer counts the fuel trims a diesel does
  not have as missing. The engine type comes from the engine itself.
- An anonymised session transcript is refused, rather than exported, if any
  trace of the real VIN is left in it, for instance in a reply layout the
  anonymiser does not recognise.
- The Android app no longer says the last session ended unexpectedly every
  time it starts: Android closing a backgrounded app is not a crash.
- The connect dialog says why a port cannot be used — Bluetooth off, permission
  not granted, nothing paired — instead of listing it beside the working ones.
- **A full scan straight after a module scan found nothing.** Going back to the
  main bus made the adapter search for the protocol again, and the search took
  longer than the scan waited. It now goes back on the protocol it already
  found. Measured on a 2019 F-250: 35 modules across both buses.
- **Monitor tests (Mode 06) showed passing tests as failed.** Some results are
  negative numbers and were read as huge positive ones. On a 2019 F-250 diesel
  that turned 19 passing tests into failures; now none fail. Tests with a limit
  on only one side are no longer called "close to failing" because of the
  side with no limit. That was 23 results on the same truck, and is now 1.
- **Community signals on the second bus were never asked.** Reading an OBDb
  definition always went to the main bus, so body-module signals such as tire
  pressures and the odometer came back "does not apply". They are now asked on
  the bus their module is on.
- **Ford modules have names.** Ford modules don't answer the standard
  "what are you" question, so almost every module was listed by address
  ("Module at 72E"). The app now reads the part number they do report, and
  names the module when that part number is a known type: body control,
  instrument cluster, ABS, door modules and eight more. On a 2019 F-250 that
  is 12 of 36 modules; the rest keep their address rather than a guess.
- **Diesel exhaust fluid level.** The DEF tank level is read from the two
  standard emissions PIDs that report it.
- Opening a module no longer erases what the scan learned about it, and the
  capability probe reaches modules on the second bus.
- **When OBDb has nothing for your model, you get the make's set.** The
  Ford-F-250 set is empty; the Ford set is not. The vehicle card says when the
  kept set covers every vehicle of the make, since many of its signals will not
  apply to yours.

## [0.5.0] — 2026-09-18

Everything this app knew came off the vehicle in front of it or out of a file
shipped with the build. This release lets it ask two outside sources — by name,
on request, and never on its own — and keeps what it learns against the VIN, so
a second visit starts ahead of the first.

### Added

- **Look the vehicle up with NHTSA.** The built-in decoder reads only what the
  VIN standard actually encodes: manufacturer, plant, model year. Model, engine
  and fuel were left blank, because this project has no licensed VIN database
  and will not guess. NHTSA's free vPIC service decodes nearly any VIN sold in
  the US, and the vehicle card now offers a button that asks it.

  It says what it will send before it sends it: the VIN, and nothing else, to a
  US government service. Each VIN is asked once — the reply is kept on this
  computer and used from then on — and Refresh asks again. Nothing is sent
  unless you press it.

- **Community signal definitions from OBDb.** Once the VIN is looked up the app
  knows the make and model, which is all OBDb organises by. The vehicle card
  names the repository for the vehicle and offers to fetch its signal set: a
  list of things worth asking this model that nobody had to measure here first.

  That request carries the model name to GitHub and no VIN. A fetched set is
  kept with its CC BY-SA 4.0 credit beside it and loads on the next start, and
  its signals are marked unverified until each has actually been read on this
  vehicle — a list of what to ask is not a measurement.

- **A full scan sweeps every bus the adapter can reach,** keys each module by
  the bus it answered on, and reports a per-bus summary with the combined
  totals. A bus where nothing answers is a warning naming both possible reasons
  rather than a failed scan, and the adapter is put back on the bus it started
  on whatever happens, so a later read does not quietly go to the wrong one.

- **Modules name themselves.** A full scan now reads the standard UDS
  identification identifiers once per module: system name, spare part number,
  supplier, hardware number and software version. A module still called "Module
  at 7A0" takes the name it reports; one that already had a name keeps it, and
  one that reports nothing keeps its address. A module that does not answer
  costs a single request, and whether it was asked is remembered.

- **A scorecard for what the app knows about a vehicle,** read by VIN with
  nothing plugged in: identity fields settled, contested or unresolved; modules
  found, how many are named from what they reported versus still an address,
  and how many per protocol; findings by outcome; whether an as-built file is
  held. `scripts/scorecard.ps1` saves timestamped snapshots and diffs two,
  exiting 1 when anything was lost. Signals, settings and write gates are not
  scored yet.

- **What a first visit learns is kept against the VIN,** so the next one starts
  ahead: the protocol the scan reached the vehicle on, the PIDs each module
  supports, what each module reports about itself, and any module that refused
  a fault read, with its reason.

- **Export a session as a replay transcript,** anonymised by default. The
  replacement VIN keeps what the real one says about model, year and plant,
  zeroes the serial number and recomputes the check digit, so the transcript
  still decodes as the same kind of vehicle without identifying one — including
  a VIN split across ISO-TP frames, which is reassembled per module address
  before it is replaced. Recorded sessions now replay in CI, and a replay that
  discovers less than the original fails the build.

### Changed

- **The as-built import is refused on a make that has none.** These files are
  Ford documents and their blocks are numbered for Ford's layout, so on another
  make the import would write the file's values against identifiers that mean
  something else there. A known non-Ford make is now refused with the reason
  named, and the panel says as-built files are not issued for that make instead
  of showing a download page and a file picker that would lead to a refusal. A
  make that has not been established yet is not refused: the per-VIN check
  already covers the wrong-vehicle case.

### Fixed

- **The first Bluetooth connect after a restart failed instead of retrying.** On
  an OBDLink MX+ the first open of the COM port after the core restarts fails
  with a semaphore timeout, and the next one succeeds. It is now retried once.
  The first failure is still reported, so the flight recorder shows a flaky
  link, and a link that fails twice fails as before.

- **Two runs of an inspection put their reads in one panel.** Progress now
  starts empty for every run, even when a retry begins while the previous run
  still counts as active, and the panel shows the run number and when it
  started.

### Safety and privacy

Both outside lookups are on request only, are listed in the privacy policy in
[docs/CODE_SIGNING.md](docs/CODE_SIGNING.md) with what each one sends and to
whom, and are documented endpoint by endpoint in [docs/API.md](docs/API.md).
Nothing else in the application contacts anything on its own.

## [0.4.2] — 2026-09-15

### Added

- **Change a setting from inside the app.** Until now no screen could: the
  Settings screen stopped at a preview, and the assistant is not allowed to
  apply anything. Both writes this app has made to a real truck were typed at
  the API by hand.

  Ask the assistant — "turn off the double honk after I leave the cabin" — and
  the change appears under its reply: the exact bytes that move, every check,
  and a button. The same flow sits on each feature in Settings. Nothing is
  written until you type a word to confirm, the module's value is read back
  afterwards, and the result tells you to cycle the key before judging it.

- **The preview shows the bytes.** Both versions of the record, read off the
  vehicle, with the byte that moves picked out.

- **A progress strip for anything the car is busy with,** on every screen,
  counting up. A scan no longer makes the rest of the app stop answering.

### Fixed

- **Updates download only when you ask.** The app still checks for a newer
  version when it starts, but the installer is fetched only when you press
  Download, and installed only when you press Install and restart.

- The preview said a change could go ahead, and the write was then refused on
  a safety check the preview never ran. They now run the same checks, and the
  flow measures speed, engine speed and voltage itself instead of relying on
  whatever an earlier screen happened to read.
- Every reconnect blocked writes until the module was asked about them again,
  although the answer had been saved. It is now read back.
- A rescan dropped the body modules a full scan had found — including the one
  the double honk lives in — and the first scan after connecting knew nothing
  from previous visits. Known modules are now kept per vehicle, not per session.
- A failed discovery calibration chose the slowest deadline, turning a full
  scan into several minutes.
- Two screens contradicted the new button: a measured setting was labelled
  "can be read … never changed", and a setting from another source promised it
  would stay unwritable although comfort settings can be tried. Both now say
  what is true, and an experimental change says so in the confirmation.
- Reading one module's codes showed none for a module the full scan had found
  faults in. A body module forwarded onto the main bus — the body controller at
  72E on the F-250 — was asked the emissions services it never answers. A
  module that answers none of them is now read with UDS, and one that answers
  neither says its codes were not read instead of looking clean.
- A refusal from one module to an emissions fault service no longer fails the
  code read for every module.
- A full scan renamed every module "Module at …", replacing the name the module
  reported about itself. Scans now keep a module's name and identity, and a
  rescan no longer clears its calibration details.
- Codes read over UDS — body and chassis modules, and every module in a full
  scan — were shown but never saved. Session history and export left them out,
  and comparing two visits said no faults changed when a brake fault had
  appeared. They are now recorded like any other code, and the comparison
  treats `P2463-00` and `P2463` as the same fault.
- A UDS code whose status only says its self-test has not run was counted as a
  fault and shown as pending. On the F-250 that was every one of ~480 codes in a
  full scan. Only codes with a failing, pending or confirmed bit are now listed
  or saved; the rest are counted in a note.

### Added

- **Compare a vehicle against how the factory built it.** The manufacturer's
  as-built file and a live read describe the same bytes at two moments; nothing
  could compare them, so the file was only ever a fallback for modules that
  would not answer.

  Comparing them answers what a live read cannot. Somebody buying a vehicle
  learns what a previous owner changed. Somebody diagnosing one learns whether a
  setting was ever touched. And anybody working out where a feature lives gets
  the search narrowed from every byte in a module to the few that have moved.

  It does not say what a changed byte *means* — no manufacturer publishes that,
  and this build will not invent it. A module that did not answer is listed
  separately rather than counted as unchanged, because a silent module counted
  as agreeing is how a comparison becomes a reassuring lie.

  Nothing in it is manufacturer-specific except who publishes such a file.

- **A feature's module is reached wherever it answers.** Reading or writing a
  setting now switches to the bus that module was discovered on and switches
  back afterwards — including when the read fails, the write is refused, or the
  change turns out to be a no-op, because an adapter left on another bus breaks
  every unrelated request after it.

  The primary bus wins when a module was found on both, which is not
  hypothetical: a 2019 F-250 exposes the module holding its door-lock
  configuration on the legislated bus as well as the body bus, because the
  gateway forwards diagnostics for it.

### Fixed

- **The engine is asked what it burns.** PID `0x51` reports fuel type, this
  build has decoded it all along, and nothing had ever read it — so when a
  procedure could not measure the fuel trims it exists for, the app explained
  fuel trims in the abstract to a truck that could have said, in one request,
  that it is a diesel. It now says the specific thing.

### Data

- Candidate mappings for mirror fold-on-lock on one 2019 F-250, **marked as
  candidates**. Owner-community documentation names the blocks; this vehicle's
  own factory file confirms the blocks exist and what the factory wrote in them.
  Neither establishes that the named bit folds a mirror, so both are unverified:
  readable, never writable, until measured on the vehicle the way every other
  mapping here was.

  The same recipe names a second block whose documented value does not fit the
  single byte this vehicle holds there. It is written down and deliberately not
  included.

**Upgrading from 0.3.2 or earlier still needs a manual install.**

## [0.4.1] — 2026-09-11

Finding the second bus turned a seven-module vehicle into a thirty-six module
one, and every screen still assumed all of them were emissions modules. This is
the catch-up.

### Fixed

- **The assistant told an owner his app could not do something it had already
  done.** Asked whether his mirrors could be set to fold, it answered "not with
  this app, and not with that adapter" — on a truck this app had written a
  configuration change to, through an adapter that had just read the bus in
  question.

  Its prompt said "This build is permanently read-only". That is not true: the
  application writes configuration and clears codes behind a typed confirmation.
  It is the *agent* that cannot, and stating that as a property of the
  application sends people off to buy software they already own. The prompt now
  draws the boundary where it actually is, and says who can.

  The same prompt described every adapter as a cheap ELM327 clone. It now
  receives the measured capabilities of the adapter actually connected.

- **Live data offered modules that can never produce it.** 29 of the 36 modules
  on a 2019 F-250 are body and comfort modules: they implement UDS and owe
  OBD-II service 01 nothing. Asking one for its supported PIDs returns nothing,
  and the picker rendered empty — which reads as a broken screen rather than as
  a question that was never going to have an answer.

  It now says what is true: this module works, it does not report live sensor
  data, and here is what it does hold.

- **The module list was thirty-six rows with nothing to separate them.** Split
  by bus, with the body group labelled and explained.

- **`scan_all_modules` appeared as a raw identifier** in the middle of plain
  English while an inspection ran. Eight tool names were missing from the
  dictionary that turns them into sentences, and every one of them would have
  done the same thing when called.

- **The report ended with hundreds of lines of the assistant's working.** Every
  call, its arguments as raw JSON, every result — pinned below the answer,
  growing with the number of modules. Collapsed behind a disclosure. Nothing is
  deleted: it is one click away, and the flight recorder and the log file both
  hold the same record in full.

### Known

An inspection interrupted by a provider running out of credit, then restarted,
showed both runs' steps concatenated in one progress panel. Filed as #52 with
the evidence and three candidate causes, none of them confirmed. Not fixed:
one screenshot is not a diagnosis.

**Upgrading from 0.3.2 or earlier still needs a manual install.**

## [0.4.0] — 2026-09-11

Measured on a 2019 F-250, where the app had been seeing two modules and calling
that the vehicle. Mapping its second bus by hand found **29 more**, 22 of them
holding configuration blocks. Everything below is what that measurement exposed.

### Changed

- **A bus no longer claims to know its own speed.** `VehicleBus` named two:
  `HighSpeed` at 500 kbit/s and `MediumSpeed` at 125. That truck's second bus
  runs at **500**. At 125 and 250 the adapter reported nothing but `CAN ERROR`;
  at 500 the same pins carried 239 frames in five seconds. Ford called the old
  one MS-CAN at 125 and the newer one HS-CAN2 at 500, so a type encoding either
  number is wrong on half the fleet.

  The type now names the pins — `Primary` for 6 and 14, `Secondary` for 3 and
  11 — and the rate is searched for, fastest first, by listening for traffic.

- **Discovery asks each bus a question it might answer.** The legislated
  broadcast is right on the primary bus and useless on the secondary one: with
  that bus demonstrably alive, `7DF 0100`, `3E00` and `0902` every one returned
  NO DATA. Body modules are not emissions modules and owe service 01 nothing.

  The secondary bus is swept by address with TesterPresent instead, and a
  negative response counts as presence — three of those 29 modules answered
  `7F 3E 12`, and treating a refusal as silence would have lost them.

- **The sweep reaches `7FF`.** It stopped at `7EF`, the tidy end of the
  conventional block. A module answered at `7F1`.

- Module keys carry the bus they answered on, so two buses with a module at the
  same address stay two modules.

### Fixed

- **`multiple_can_buses` was never set true by anything, anywhere.** Every
  bus-switching path was unreachable on every adapter ever connected, including
  the ones that could plainly do it. A capability nothing grants is a feature
  nobody has.

- **Bus switching used a command never confirmed to reach the second channel.**
  `ATPB` reconfigures a protocol; on STN hardware the second channel is a
  different thing. `STP53` selects it and `STPBR` sets its rate, both measured
  working.

- **A procedure that measured nothing reported success.** `warm_idle` exists to
  read fuel trims at operating temperature. It named `short_term_fuel_trim_1`
  and `long_term_fuel_trim_1`; the catalogue calls them `short_fuel_trim_b1` and
  `long_fuel_trim_b1`. Neither resolved, so it ran on a warm engine, measured no
  fuel trims, and said it had succeeded.

  Correct ids are not enough — the truck is a diesel and has no fuel trims to
  report. The result now carries what was declared, what was unavailable, and
  whether it was complete, and says plainly that a missing signal can be a fact
  about the engine rather than a fault. Two tests now compare every procedure's
  declared signals against the signals that exist.

### Known

**None of the second-bus code has been run against a vehicle.** The hand
measurement says what is there; it does not say this finds it.

Silence on the secondary bus is still reported as silence. An adapter that
accepts every bit-rate command is not necessarily wired to pins 3 and 11, and
nothing on the wire tells the two apart.

**Upgrading from 0.3.2 or earlier still needs a manual install.**

## [0.3.9] — 2026-09-11

### Added

- **A module scan sweeps the second bus.** Body, comfort and instrument modules
  — the ones owning nearly everything configurable — commonly sit on a slower
  body bus, and a tool that only asks the fast one sees the powertrain and calls
  it the vehicle. When the adapter accepts the bit-rate commands, the scan now
  switches, sweeps, and switches back.

  Every bus is reported separately, including ones where nothing answered. That
  distinction is the point: an adapter can accept every command and still not be
  wired to the pins the second bus uses, and nothing on the wire tells the two
  apart. So silence is recorded as silence, never as "this vehicle has no second
  bus".

  A module key now carries the bus it answered on. Two buses can each have a
  module at `7E8`; a key built from the address alone would file the second on
  top of the first, and the scan would report fewer modules the more buses it
  swept.

  Nothing here has met a real body module yet.

### Changed

- **Updates download in the background and install without windows.** The
  download starts as soon as a release is found, with progress, and the button
  only offers to install once the bytes are on disk — the wait happens before
  the decision instead of after it. The installer then runs silently: no wizard,
  no uninstaller dialog, and the app is relaunched when it finishes.

  This uses flags the generated installer already had. In silent mode it also
  closes the running application itself rather than asking, which is what makes
  it safe to start from inside the app being replaced.

  The crash marker is cleared before the installer starts rather than on the way
  out, because the installer does not wait for this process to finish tidying up.

## [0.3.8] — 2026-09-11

### Added

- **The app keeps a log.** Daily files under the application's own data folder,
  seven kept. Until now logging went to stdout, and a release build is a Windows
  GUI binary with no stdout — so it went nowhere. An installed build ran for
  eleven minutes, froze, and left a hash in the Windows event log and nothing
  else. The file writer is unbuffered on purpose: buffering loses whatever had
  not been flushed when the process died, which is the part worth reading.

- **A run that ends badly is noticed.** A marker file is written at startup and
  removed on a clean exit. A process that freezes, is killed, or loses power
  never removes its own, so finding one at the next launch is proof the last run
  did not end properly — the one failure that cannot report itself while it is
  happening. The updater clears the marker before replacing the app, because
  leaving on purpose is not crashing.

- **"Reporting a problem" in Settings, and a banner after a bad run.** One piece
  of text with the version, the machine, how the last run ended, and the end of
  the log, over three buttons: copy it, save it to a file, open the log folder.
  No account, no form, nothing to sign up for.

  Nothing is sent anywhere. A log carries VINs, fault codes and file paths with
  somebody's own name in them, so it moves only when a person moves it.
  [#50](https://github.com/christianOrona/wtfault-scanner/issues/50) covers
  sending one to an endpoint the project hosts, with its own consent.

- Panics are written to the log before they reach a stderr nobody can see.

## [0.3.7] — 2026-09-11

### Changed

- **The splash spinner turns the whole time the card is up.** It used to stop
  and fill once the boot steps finished, which on a fast machine is nearly
  immediately — so the ring was a static dot for almost the entire time anyone
  was looking at it. The card has a floor on how long it stays; the indicator
  now matches it.

- The corner no longer reads "Ready". It says what is happening, or
  "Finishing up…" once the steps are through.

The card's timing is unchanged and is worth stating plainly: it stays up for at
least eight seconds, and longer if the core is still starting. Brand flourish.

## [0.3.6] — 2026-09-11

### Changed

- **The splash shows the artwork it was always meant to show.** The banner —
  the truck, the logo, the tagline — instead of the square app-icon art. The
  file being imported was named `splash.png` and had been the icon all along,
  so every request to "use my image" was already satisfied by the code and
  still wrong on screen. Re-encoded at 1400px: 1.6 MB of PNG became 238 KB.

- **Something moves the whole time the app is starting.** A ring beside the
  step name, turning continuously. The progress bar underneath only advances
  when a step completes, which on a slow core is several seconds of a screen
  with nothing happening on it — indistinguishable from a screen that has
  hung. The ring stops and fills once everything is done; a spinner next to
  the word "Ready" claims work that is over.

- **"What changed?" is no longer a wall of monospace.** It rendered the raw
  markdown in a `<pre>`: asterisks, headings, and the hard line breaks at
  column 78, which made every release look like log output. The notes are the
  same published words, now read for their shape — the claim of each entry,
  its explanation underneath in smaller type and capped at two lines, over a
  link to the full text. Notes written for one medium do not survive being
  pasted into another.

### Noted

- Updating without closing the app is [#48](https://github.com/christianOrona/wtfault-scanner/issues/48).
  A running Windows process holds its own executable open, so it cannot be
  replaced in place — that needs staged folders and a helper that swaps them
  after exit. Doing that quietly with unsigned installers is also precisely
  what a compromised app would do, so signing comes first.

## [0.3.5] — 2026-09-11

### Fixed

- **The app would not get out of its own installer's way.** Pressing "Update
  now" downloaded the installer, checked its size, and started it — and then
  kept running. The installer's first act is to remove the version already on
  the machine, which it cannot do while the app is holding those files open.

  It failed badly rather than harmlessly. The uninstall entry was removed
  before the file deletion was attempted, so the machine was left with an older
  build installed and nothing in Add/Remove Programs pointing at it. Measured
  on a real machine: a running 0.3.3 pressed the button and came back as
  **0.3.1**, unregistered. A failed update that downgrades you is worse than
  one that changes nothing.

  The core now quits itself 750 ms after starting the installer — long enough
  for the response to reach the window, short enough that nobody can click
  through the installer's first page before the files are free.

- The button no longer lies while this happens. Its success branch was empty,
  on the theory that the window was about to disappear on its own; it did not,
  so a spinner reading "Downloading" sat on top of a failed install. It now
  says it is closing for the installer.

This is the bug that 0.3.4 existed to find. 0.3.4 shipped with nothing in it so
that exactly one thing could be blamed if the install failed, and it was.

## [0.3.4] — 2026-09-11

Nothing in this release changes how the scanner talks to a vehicle. It exists
so that the last untested step of the updater — the one that actually replaces
the running application — gets run once with someone watching.

0.3.3 proved the parts either side of it: the check finds a newer tag, the
banner appears, the button is wired, and the download address is now accepted.
What has never happened in one continuous go is: download the installer,
verify its size, launch it, and come back as a newer version. Every earlier
attempt stopped before that point, for a different reason each time.

So the payload is deliberately empty. If this install lands, the only thing
that changed is the number, and the update path is proven. If it doesn't, the
failure belongs to the updater and nothing else — which is the entire point of
shipping it with nothing else in it.

## [0.3.3] — 2026-09-11

### Fixed

- **The updater refused to download its own installer.** The allowlist of hosts
  a release asset may come from held `api.github.com` and
  `objects.githubusercontent.com` — the CDN host a download *ends up* on after
  the redirect. Every asset GitHub publishes starts from
  `github.com/{owner}/{repo}/releases/download/...`, which was not on the list,
  so no update could ever install.

  Found by pressing the button. The 0.3.1 banner correctly offered 0.3.2, and
  "Update now" answered *"the installer is hosted at an unexpected address"*.

  The tests were green because every one of them used a CDN URL. They were
  careful about rejecting `example.com`, plain `http://`, and
  `githubusercontent.com.evil.com`, and never once tried the address GitHub
  actually produces. A test suite can be thorough about the wrong thing.

  So 0.3.1 was half a fix: it made the interface ask, which was the bug it set
  out to solve, and the install behind the button had never worked either.
  Nobody noticed because nobody had pressed it.

- `github.com` is allowed but not as a bare host. Anyone can publish a release
  there, so a host check alone would accept an installer from any repository on
  the site — a `github.com` URL must be under this project's own releases path.

- The version this binary reports and the version its installer carries are now
  pinned equal by a test. If they drift the updater loops forever: it compares
  the published tag against the running version, so an installer stamped 0.3.3
  that installs a binary reporting 0.3.2 offers the same update, installs it,
  and is still out of date — with no error anywhere, because every step worked.

**This cannot fix itself in the field.** 0.3.1 and 0.3.2 both carry the broken
check, so either needs one manual install of 0.3.3 before updates work.


## [0.3.2] — 2026-09-11

The release where writes actually reached a vehicle.

### The headline

- **First configuration write to a real vehicle.** AutoLock on a 2019 F-250,
  `DE0E` byte 4 `01` -> `00`, read back and confirmed by the owner against the
  dash menu. It took four fixes to get there, and none of them would have
  worked alone.

- **The part worth remembering.** Immediately after the write the dash still
  showed the old value. Every machine-checkable signal said it had worked — the
  module accepted it, the read-back returned the new bytes, nothing reverted —
  and the vehicle behaved as though nothing had changed. It took an ignition
  cycle for the module to latch it. One key cycle away from being filed as "the
  mapping is wrong". Now recorded in the profile, pinned by a test, and warned
  about on every successful write.

### Adapters

- **STN firmware is recognised by asking, not by matching a name.** `STI` was
  gated on the banner or vendor containing "STN", "OBDLINK" or "SCANTOOL". An
  OBDLink MX+ answers `ELM327 v1.4b` and `OBD SOLUTIONS LLC` — so the flagship
  STN device failed all four tests and was told, in its own capability caveats,
  to go and buy an OBDLink MX+.
- **Long requests go through `STPX`.** The old probe tested one transmit form of
  two; the ELM request form caps at seven data bytes on *every* device, STN
  included. An adapter that segments perfectly well was recorded as unable to
  write, which is the single capability gating configuration changes.
- **Adapter fitness as data**, including whether an absence of findings means
  anything. A clean scan through a failing link is the link's silence wearing
  the vehicle's clothes, and the agent is now told so.
- An interrupted command is re-sent rather than triggering a full warm start.
  Answering #11 from the session database: all 611 `stopped` responses were in
  one session, all on `ATSH` during an address sweep, all inside 50 ms.

### Knowing what vehicle this is

- **One `VehicleIdentity`** assembled from evidence that was previously
  collected and discarded. Holds candidates rather than answers, so two sources
  disagreeing stay visible instead of one silently winning.
- **One interface for every source of vehicle knowledge**, ordered by authority
  and never merged. Licence travels with the answer.
- **As-built import**, VIN-checked. A file for another vehicle is refused with
  both VINs named.
- **Measured mappings are offered to similar vehicles** as candidates to check
  by prediction, and refused a write until confirmed here.

### Safety and privacy

- **API keys moved to the OS credential store.** Migrated from the plaintext
  file and then removed from it — a migration that left a copy behind would have
  improved nothing while looking like it had.
- **The VIN can be withheld from models outside your control.** The distinction
  is whose machine, not local versus hosted.
- **Imported profiles arrive unverified**, whatever the file claims about
  itself.
- **Guided procedures** that put the vehicle in a state and measure it there,
  with anything needing road speed described and refused rather than walked
  through.

### Interface

- A splash that closes itself, reports the boot step actually running, and
  carries the project links.
- "Where is it?" on a trouble code: a zone on a generic silhouette, captioned as
  what it is.
- The assistant can ask you questions with buttons rather than burying them in a
  paragraph.

## [0.3.1] — 2026-09-11

### Fixed

- **The update prompt never appeared.** The core could check for a newer
  release and install one; nothing in the interface ever asked it, so a 0.2.0
  install sat beside a published 0.3.0 and said nothing. An endpoint with tests
  is not a feature until something calls it.

  Note that this fix cannot reach an install older than 0.3.1: the code that
  does the asking ships *in* the update. One manual install, and after that
  updates announce themselves.

- The version comparison is now pinned by test, including the case that
  matters here — a release tag carries a `v` and a package version does not.

## [0.3.0] — 2026-09-11

Talk to any vehicle, not just the one this was built against.

### The bug that shaped this release

- **A hardcoded 11-bit broadcast header made every 29-bit vehicle look absent.**
  Fixed in five places: broadcast headers, the full-vehicle scan, module
  capture, the configuration write path, and the community catalogue. On a 2023
  Odyssey this turned "every protocol returns NO DATA" into a VIN, two modules,
  readiness and live data — and auto-detection then succeeded on the *first*
  probe, because the protocol sweep had only ever been compensating for our own
  malformed request.
- **29-bit addressing throughout**: `ATCP`/`ATSH` splitting for adapters that
  reject the one-command form, 29-bit response parsing, 29-bit address sweeping,
  and module addresses stored as text so `18DA10F1` is expressible.

### Knowing what a vehicle can do

- **Read-only capability probing**: which identifiers a module holds, which
  diagnostic sessions it grants, whether it implements security access. Never
  requests a programming session.
- **Write-gate probing**: establishes whether a module accepts writes at all, by
  asking it to write to an identifier it has just reported as absent. Nothing
  can land, and the refusal is the measurement.
- **A negative response code now carries its consequence.** `securityAccessDenied`
  and `requestOutOfRange` used to reach a person as the same shrug.
- **Uncatalogued codes say what can be measured next** instead of ending there.

### Knowledge from outside this project

- **Community signal definitions** in the OBDb format, matched to the vehicle,
  labelled by how closely, and never presented as measurement.
- **Factory as-built import**, with the block↔identifier correspondence measured
  on a vehicle rather than assumed.
- **One configuration mapping measured on a real vehicle**, scoped by exact VIN.

### Adapters that misbehave

- Bluetooth pairing creates two COM ports and only one reaches the adapter; the
  dead one is now named as such rather than listed beside the live one.
- A Bluetooth port no longer gets a baud sweep it cannot need — six open/close
  cycles thrashing an RFCOMM link was the "it connects and then disconnects".
- Line speed and protocol are remembered per adapter; connect went from 8519 ms
  to 2890 ms on a cable that answers at 500000.
- Errors are recognised when they arrive garbled, including truncated ones.
- Recovery from adapter glitches, and a learned response window rather than an
  assumed one.
- The socket is checked for power before nine protocols are tried on it.

### Interface

- The splash stays long enough to be seen, and a click or key skips it.
- The flight recorder can be exported, with the raw adapter lines intact.

### Known limits

- **A cheap ELM327 clone cannot perform a configuration write.** A 13-byte
  request comes back `?` from the adapter in 11 ms and never reaches the
  vehicle. STN hardware — OBDLink EX or MX+ — is what this needs.
- The interface lags the core: it can find a failing part without showing where
  it is, and buries past sessions below the fold.

## [0.2.0] — 2026-09-10

Configuration writes, and the machinery that makes them safe to have.

### Changing a setting, not just reading one

- **Configuration writes**, behind a typed confirmation, a full precondition
  list, and mandatory read-back verification. A module answering "accepted" is
  not treated as a changed setting: the record is read again and compared, and
  a write that cannot be verified is reported as unverified with the final
  state unknown.
- **Reading a feature current setting**, including the case where no mapping
  exists - which reports what is known, what is not, and the four steps that
  would establish the rest, rather than a refusal.
- **Configuration capture and diff**: the procedure that turns an unmapped
  feature into a mapped one. Capture, change the setting with a tool that
  already knows how, capture again, and the bits that moved are the mapping.
- **Per-operation verification.** Knowing where a setting lives is not knowing
  that it can be changed. Reading and writing carry separate evidence, and
  write evidence is absent by default.
- **One complete capability ships**, scoped by exact VIN to the built-in
  virtual vehicle, so the whole flow works out of the box with no car.

### Honesty about what is known

- **Confidence is derived from evidence, never asserted by the model.** A
  finding claiming to be measured with nothing to cite does not get measured
  confidence.
- **Severity and confidence are separate.** A serious problem the evidence does
  not establish now says both things.
- Two permanent ceilings: a permission level, and a risk class that refuses the
  braking, steering and throttle path, immobilisers, keys and firmware as
  policy rather than as an unfinished feature.

### Fixed from real driving

- **A failed bus init no longer passes as a working protocol.** On a CAN-only
  vehicle the app used to settle on ISO 9141-2 because `BUS INIT: ...ERROR`
  classified as informational.
- **Parameters that time out stop being asked.** Three PIDs were each hitting a
  six-second ceiling across roughly 1,350 requests.
- **The cylinder contribution range is catalogued**, after P0269 was read from
  a real vehicle with no description.
- **A database is no longer reported as malformed when it is not.** The message
  now names the file and says the history is probably not lost.
- **A second CAN bus is detected rather than assumed absent.**

### Safety

- The assistant cannot change a vehicle setting or clear codes. That is an
  explicit capability flag with a registry-wide test, not a side effect of a
  build ceiling - which is what it used to be, and which would have silently
  handed a model those operations when writes were enabled.

## [0.1.0] — 2026-09-08

First release. It reads a real vehicle, and it has been run against one.

### Reading the vehicle

- **OBD-II (SAE J1979)** services 01, 02, 03, 04, 06, 07, 09 and 0A — live data,
  freeze frame, stored and pending codes, on-board monitor test results, vehicle
  information and permanent codes.
- **UDS (ISO 14229)** services 0x10, 0x19, 0x22 and 0x3E, which is what reaches
  the modules the emissions services cannot address.
- **Full-vehicle scan** across the 0x700–0x7EF diagnostic address range, asking
  every module that answers for its fault memory — and distinguishing a fault
  failing *now* from one merely stored.
- **Mode 06 self-test measurements**, showing each monitor's measured value next
  to the limit it is judged by. Pass/fail and margin are exact even where the
  unit scaling is unverified, because both sides share the scaling.
- **Emissions readiness**, per module, with the used-car reading: no stored codes
  plus unfinished self-tests usually means the codes were cleared recently.
- **Session comparison** — two sessions, what appeared, what cleared, what moved.

### The agent

- Bring your own model: Anthropic, xAI, Ollama, or any OpenAI-shaped endpoint.
  The tool layer is vendor-neutral JSON Schema, so the choice is a dropdown.
- Typed tool registry behind a capability gate that refuses anything not on the
  list, including anything the build compiled off.
- Provenance on every claim: `measured` from your vehicle, `catalog` from the
  standard, or `model_knowledge` — never blended, and repair costs are always
  the third one and always a range.
- **Owner or buyer**, and **practical / neutral / blunt** tone, both of which
  change what the report leads with.

### The app

- **Easy and Advanced** overlays over the entire UI. Easy puts a plain sentence
  where you are already looking and hides identifiers and hex; Advanced shows
  everything. Neither hides the evidence link.
- **Flight recorder**: every command and reply in an append-only log, reachable
  from any number on screen.
- Live data with a signal budget measured from what your adapter actually
  achieves rather than a hardcoded assumption.
- Vehicle knowledge as versioned data, not code — YAML in a folder, loaded at
  startup, labelled on screen with the file it came from.
- A **virtual vehicle** — a 2019 F-250 with five modules, realistic sensor drift
  and injectable faults — so all of the above works with no car present.

### Hardware

- Finds the adapter's line speed by sweeping, rather than assuming 38400. A
  wired FTDI cable at 500000 baud works.
- Recognises STN-series hardware and uses the extra throughput.
- Tries each protocol explicitly instead of trusting automatic detection.

### Known at the time of release

See [Status](README.md#status). The short version: Windows-only in practice,
Mode 06 unit scalings unverified, no manufacturer-specific decoding yet,
configuration writes compiled off by design.
