# Icon, Ask your mechanic, Garage, dashboard layouts and Android Auto

Approved in chat on 2026-12-15. Four requests that came out of putting the
phone build on a Pixel 9.

## Why

- The launcher icon is the whole logo card (text included) on white. Android
  crops it to a circle, so it reads as a smudge next to other apps.
- A code explains itself and shows where the part is, then stops. The obvious
  next step, "so what do I do?", means retyping the code into Ask.
- Every car is already kept apart in the database (by VIN), but nothing shows
  that. Connecting a second car looks like it was forgotten.
- Someone asked for Android Auto and for more control over the Live dashboard.

## Decisions

### 1. Icon
A new mark in the logo's style: the wrench-bot face and the blue-to-orange arc
on the logo's dark navy, no text, sized for Android's adaptive-icon safe zone.
Drawn as SVG, rendered to PNG, and run through `tauri icon` so desktop, Android
and iOS all match. The About screen uses the same art.

### 2. Ask your mechanic
- A button on every code ("Ask your mechanic") and one for the whole list
  ("Ask your mechanic about these N codes").
- It opens Ask and sends a first message the person can read: the code(s),
  status, meaning, where the part is, the freeze frame if one was read, and the
  car. The agent already has the connection context and its own tools.
- The message is built by one pure function with tests, so its wording is
  pinned.

### 3. Garage (one profile per car)
- New screen "Garage" (first row of More on a phone; a tab on desktop).
- One card per car that has at least one session: nickname or year/make/model,
  VIN tail, first and last visit, number of visits, latest codes, number of
  findings. The connected car is marked.
- Rename a car (nickname, stored in a new `vehicles.nickname` column).
- A car that gave no VIN shows as "Car without a VIN, seen <date>" with two
  actions: **Name it** (keeps it as its own car) and **It's my <car>** (moves its
  sessions onto that car and deletes the empty row).
- API: `GET /api/v1/garage`, `PATCH /api/v1/garage/{id}` `{nickname}`,
  `POST /api/v1/garage/{id}/merge` `{into}`.

### 4. Live dashboard layouts
- A layout is an ordered list of tiles. Each tile: signal id, style (number,
  gauge bar, or sparkline), size (normal or wide), optional low and high
  warning limits, and whether it shows on the car screen.
- Saved per car (by VIN; cars without one share the "default" layout) in a new
  `dashboard_layouts` table, so the Android Auto screen reads the same thing.
- Live gets an "Edit dashboard" mode: move tiles up and down, change style and
  size, set warnings, toggle "On car screen". Starting Live on a car with a
  saved layout picks its signals instead of the automatic pick.
- API: `GET /api/v1/dashboard?vin=…`, `PUT /api/v1/dashboard` `{vin, tiles}`.

### 5. Android Auto (sideloaded, for the owner only)
- A Car App Library service in the existing Android project, declared as an
  IoT app. Not for Play: the scanner is not a category Google accepts. The
  owner turns on Android Auto developer mode and "Unknown sources" once.
- The car screen is a client of the core the phone app already runs on
  `127.0.0.1:8787`. If the core or the adapter is not there it says "Open
  WTFault on your phone and connect to the adapter."
- Screens: **Dashboard** (grid of the layout's car-screen tiles, refreshed about
  every 1.5 s, a tile past its warning limit says so) and **Codes** (list of
  stored codes with their meaning, and "Read again").
- Templates only: numbers and text, no drawn dials. That is the platform's rule
  for non-navigation apps.

## Approaches considered

- **Android Auto:** a thin client of the running core (chosen), against moving
  the core into a foreground service so the car can start it alone. The second
  is better but rebuilds how the Android app starts; it can follow.
- **Dashboard storage:** server table (chosen) against browser storage. Browser
  storage is invisible to the car screen.
- **Cars without a VIN:** fix them up afterwards in the Garage (chosen) against
  asking "which car is this?" on every connect. The second interrupts every
  connection to an old car; it can follow if fixing afterwards proves tedious.

## Non-goals

- Publishing to Play, Android Automotive OS, voice on the car screen.
- Starting the core from the car screen without the phone app open.
- Drag-and-drop on the dashboard (buttons move tiles; dragging on a phone
  fights scrolling).
