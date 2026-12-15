import { useEffect, useRef } from "react";

/**
 * Lets Android's Back close whatever is open, before it closes the app.
 *
 * The Android shell sends Back to the web view's history, and the app had
 * none: one page, no entries, so Back left the app from anywhere, including
 * from inside a sheet or half way through reading a session.
 *
 * Handlers stack: a sheet opened over a detail screen is closed first, then
 * the detail screen, then the tab, in that order. However many are open, the
 * history holds exactly one extra entry (the guard) while any is. Back
 * consumes the guard and closes the newest handler; if others are still open
 * the guard goes straight back. Counting one history entry per handler looked
 * simpler and was not: closing two things in one render meant two
 * `history.back()` calls in the same task, which a browser may merge into
 * one, and the leftover entries then swallowed the next real Back presses.
 *
 * `onBack` may return `false` to refuse, for something that must not be
 * interrupted (a write to the car in flight). Back then does nothing at all,
 * rather than falling through to the next handler and unmounting the screen
 * that is waiting for the answer.
 *
 * On desktop nothing presses Back, so the guard entry is harmless.
 */
type Entry = { onBack: () => boolean | void };

const stack: Entry[] = [];
/** Whether the guard entry is in the history now. */
let guarded = false;
/** Pops we caused ourselves (taking the guard out), which close nothing. */
let ignorePops = 0;
let removalScheduled = false;
let listening = false;

function pushGuard() {
  if (guarded) return;
  try {
    window.history.pushState({ wtfaultBackGuard: true }, "");
    guarded = true;
  } catch {
    /* A history the page cannot write to just means Back does not help. */
  }
}

function listen() {
  if (listening || typeof window === "undefined") return;
  listening = true;
  window.addEventListener("popstate", () => {
    if (ignorePops > 0) {
      ignorePops -= 1;
      return;
    }
    // The user pressed Back and the guard is gone.
    guarded = false;
    const top = stack.pop();
    if (top && top.onBack() === false) stack.push(top);
    if (stack.length) pushGuard();
  });
}

/** Take the guard out once nothing needs it, after every change in this render. */
function scheduleGuardRemoval() {
  if (removalScheduled) return;
  removalScheduled = true;
  queueMicrotask(() => {
    removalScheduled = false;
    // Something reopened in the same render (a tab change closes one handler
    // and opens another): the guard is still wanted, so keep it.
    if (stack.length || !guarded) return;
    guarded = false;
    ignorePops += 1;
    try {
      window.history.back();
    } catch {
      ignorePops -= 1;
    }
  });
}

export function useBackHandler(active: boolean, onBack: () => boolean | void) {
  const handler = useRef(onBack);
  handler.current = onBack;

  useEffect(() => {
    if (!active) return;
    listen();
    const entry: Entry = { onBack: () => handler.current() };
    stack.push(entry);
    pushGuard();
    return () => {
      const i = stack.indexOf(entry);
      if (i === -1) return; // Back already closed it.
      stack.splice(i, 1);
      if (!stack.length) scheduleGuardRemoval();
    };
  }, [active]);
}
