// What the car is being asked, right now, where nobody can miss it.
//
// # Why this exists
//
// A full scan of a two-network truck sweeps 255 diagnostic addresses and takes
// upward of a minute. Every screen that could have said so put its own small
// spinner somewhere inside itself — the header, a button, a pane the user had
// since navigated away from — and the reasonable conclusion from a window with
// no visible spinner and no new results is that the application has hung. It
// was reported as exactly that: "is the full scan stuck?"
//
// So: one strip, under the header, on every screen, for any operation from any
// pane or from the assistant. It comes from the server's own answer to "what is
// the adapter doing", not from whichever component happened to start the work,
// which is the only way it can be right when the work was started somewhere
// else.
//
// # Why it counts up rather than across
//
// There is no progress to report. The adapter knows how many addresses are
// left; it cannot know how many of them will answer, and an address that
// answers costs a tenth of what a silent one does. A bar filling at a rate
// nobody can honour is a worse lie than a number counting up, and the number is
// what actually answers the question being asked — this has been going for
// forty seconds, not two hundred.

import { useState } from "react";
import type { AdapterBusy } from "../api/types";
import { useIsPhone } from "../hooks/useIsPhone";

/** Roughly how long each operation runs, measured on a 2019 F-250.
 *
 * Used only to set expectations in words. Nothing branches on it, and an
 * operation missing from here simply gets no estimate rather than a made-up
 * one. */
const USUALLY: Record<string, string> = {
  "a full scan of every module": "about a minute on a vehicle scanned before, longer on the first pass",
  "a scan for modules": "a few seconds",
  "a comparison against the factory configuration": "a minute or two — it reads every module",
  "a capability probe of one module": "a few seconds",
  "reading the as-built configuration": "a few seconds",
};

export function BusyBar({
  busy,
  phoneNote,
}: {
  busy: AdapterBusy | null | undefined;
  /** On a phone, more about the work the app itself started (the scan after
   *  connecting), shown when the strip is expanded. One strip, not two. */
  phoneNote?: string;
}) {
  const phone = useIsPhone();
  const [open, setOpen] = useState(false);
  // Not for the first second. Live data asks the car a question twice a
  // second and each takes a tenth of one, so a strip for every request blinked
  // on and off above the graphs and pushed the page down each time. This is
  // for the wait somebody starts to wonder about, and nobody wonders about a
  // read that is over before they could.
  if (!busy || busy.seconds < 1) return null;
  const usually = USUALLY[busy.doing];
  // On a phone the strip is one line: what and how long. The expectation and
  // the "everything else waits" sentence are the same words, one tap away;
  // three lines of status above every screen was a third of the screen.
  if (phone) {
    return (
      <div className="busybar busybar-phone" role="status" aria-live="polite">
        <button
          className="busybar-line"
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
        >
          <span className="spin" aria-hidden="true" />
          <strong className="busybar-what">{busy.doing}</strong>
          <span className="mono">{formatElapsed(busy.seconds)}</span>
          <span className="busybar-chev" aria-hidden="true">{open ? "▴" : "▾"}</span>
        </button>
        {open && (
          <div className="busybar-more">
            {usually && <div>Usually {usually}.</div>}
            <div>The car answers one question at a time, so everything else waits for this.</div>
            {phoneNote && <div>{phoneNote}</div>}
          </div>
        )}
      </div>
    );
  }
  return (
    <div className="busybar" role="status" aria-live="polite">
      <span className="spin" />
      {/* The server names the operation in the lower case of a sentence, because
          that is where it is also used ("busy with a full scan of every
          module"). Here it is the heading, so the first letter is raised in CSS
          rather than by keeping two spellings of the same string in sync. */}
      <strong className="busybar-what">{busy.doing}</strong>
      <span className="mono">{formatElapsed(busy.seconds)}</span>
      {usually && <span className="faint">usually {usually}</span>}
      <span className="spacer" />
      {/* Said plainly, because the alternative reading of a frozen button is
          that the application is broken. */}
      <span className="faint">
        The car answers one question at a time, so everything else waits for this.
      </span>
    </div>
  );
}

function formatElapsed(seconds: number): string {
  if (seconds < 60) return `${seconds}s`;
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${m}m ${String(s).padStart(2, "0")}s`;
}
