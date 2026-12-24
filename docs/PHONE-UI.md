# The phone layout

Below 760 px wide the app is a phone app, not the desktop squeezed. This page
says why it looks the way it does, so later changes keep to the same rules.
The desktop layout above 760 px is unchanged.

## What was wrong

Tested on a phone (0.7.3), everything worked, but:

- **Eleven tabs in a sideways strip.** Most of them were off screen, and
  nothing showed that they were there.
- **The module list and the connection bar sat above every screen**, so the
  part you came for started half way down.
- **Tables scrolled sideways** inside their boxes; key columns had fixed widths.
- **Walls of text.** Banners and explanations written for a wide window
  filled the screen before the first button.
- **Several equal buttons per header**, small (some 11 px text), with hover
  tooltips that a touch screen never shows.
- **3D holograms opened by themselves**, several at a time, on a phone GPU.
- **Android Back left the app** instead of closing what was open.

## What makes a touch UI work

What the guidance agrees on, and what each point means here:

| Principle | Source | What we did |
|---|---|---|
| 3 to 5 top destinations in a bottom bar, always visible, reachable by the thumb | Material 3 navigation bar; Hoober's thumb-zone studies (most phone use is one-handed, and the bottom of the screen is the easy reach); NN/g on hidden navigation lowering discovery | Five tabs at the bottom: Check, Codes, Live, Ask, More |
| Touch targets of 44 to 48 px, whole rows tappable | Material (48 dp), Apple HIG (44 pt), WCAG 2.5.5 | Buttons and inputs at least 44 px, list rows 56 px, small buttons 36 px |
| 16 px body text, nothing under 12 px | Material type scale; 16 px also stops Android and iOS zooming into a focused field | Phone font sizes overridden in the phone styles |
| One primary action per screen, where the thumb is | Material (one prominent action); Hoober | A sticky action bar above the bottom nav with the one main button; the rest in a "More" sheet |
| Progressive disclosure: the answer first, the detail one tap away | NN/g; Material | One sentence first, the rest under "Why?" or an ⓘ hint. Nothing is deleted |
| One column of cards and lists, no sideways scrolling | Material layout guidance for compact width | Tables become stacked rows with the label beside each value |
| Glanceable when you are at the car: big numbers, few of them | Google's Design for Driving guidelines; how OBD apps like Car Scanner and Torque show live data | Live data as large tiles with a small trend line |
| Bottom sheets for choices and details, not new pages | Material bottom sheets | Module picker, connection details, gauge picker and menus are sheets |
| The system Back button closes the top thing first | Android navigation guidance | Back closes a sheet, then a detail screen, then returns to Check, then leaves the app |
| No hover | Touch screens have none | Tooltips that mattered became ⓘ hints; hover styles are off on touch |

## How the app is arranged on a phone

- **Top bar**, one line: the screen's name, the module chip ("SIM ENGINE
  CONTROL ▾") that opens the module picker, and the connection chip that opens
  the connection sheet (vehicle, adapter, assistant, Easy/Advanced, Rescan,
  and Disconnect last).
- **Bottom bar**:
  - **Check**: the checkup. It runs by itself on connecting, shows its steps,
    and ends in one answer whose top problem is the sticky button ("What to
    do"). Everything else about it is a row or a sheet. The AI report is a card
    under it, never the way in. The quick checks (readiness, monitor tests,
    calibration, module probe) are folded cards.
  - **Codes**: "This module" (the codes as cards, Re-read at the bottom) and
    "Whole car" (the full scan, with one verdict line first).
  - **Live**: "Live data" (tiles, a sheet to choose what to watch, Start at
    the bottom) and "Guided tests" (a list, then a detail screen).
  - **Ask**: a chat, with the box at the bottom and a camera button beside it.
    The one screen here that works with no car, for a photo or a video. Under
    each message are its actions (Reply, Edit, Resend, Copy), and Send turns
    into Stop while an answer is being written. An empty chat offers the last
    three; *Past chats*, in the menu, has the rest.
  - **More**: Settings on the car, Adapter, Flight recorder, Sessions, App
    settings. Each opens as its own screen with a back arrow.
- **Holograms** load only when you tap "Where is it?", one at a time.
- **Desktop-only controls** (open a folder, probe COM ports) are hidden.
- **Confirmations** that write to the car (clear codes, change a setting)
  ignore Back while the write runs, so the result is never lost.

## Rules for new screens

1. Wider than 760 px must not change. Phone styles go inside
   `@media (max-width: 760px)`; phone-only markup goes behind `useIsPhone()`.
2. One main action, in `<PhoneActions>`. Everything else in `<ActionMenu>`.
   Never a destructive action in the sticky bar.
3. Long text goes in `<Disclosure>` or `<Hint>`. Warnings and "unverified"
   marks stay visible; shorten them, never drop them.
4. Any screen or sheet that opens inside a pane registers with
   `useBackHandler`, so Back closes it.
5. No tables that scroll sideways, no fixed pixel widths, no `title` as the
   only place information lives, no `autoFocus` on a confirmation field.

The building blocks are in `apps/desktop/src/components/phone.tsx`,
`hooks/useIsPhone.ts` and `hooks/useBackHandler.ts`; the shell is in
`components/shell/`; the styles are in `src/styles/phone-*.css`.

## What it looks like

Taken in the CI emulator against the virtual vehicle (a 393 px wide screen).
The emulator job takes these again on every run and keeps them in its
`android-emulator-report` artifact, under `phone-ui/`.

| | | |
|---|---|---|
| ![Check](screenshots/phone/check.png) | ![Codes](screenshots/phone/codes.png) | ![Live data](screenshots/phone/live-running.png) |
| Check | Codes | Live data |
| ![Module picker](screenshots/phone/module-sheet.png) | ![Connection](screenshots/phone/connection-sheet.png) | ![More](screenshots/phone/more.png) |
| Module picker | Connection | More |

The rest are in `screenshots/phone/`.

## Not checked on a real phone yet

The emulator pictures confirm the layout, the space kept clear of the status
and gesture bars, and that Back closes sheets and screens without leaving
the app. They don't cover:

- The keyboard with the Ask box and the settings forms (the page is kept
  above it, but nothing has typed yet).
- A phone with a notch or a different WebView than the emulator's.
- The hologram's touch scrolling.
- Anything that needs the truck: live data rates, guided tests, writes.
