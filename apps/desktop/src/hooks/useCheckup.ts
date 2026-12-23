// The checkup of the connected car, as the core is running it.
//
// The core owns it. This only asks how it is going, so a page that was
// reloaded, or that a phone put to sleep, picks it up where it is.

import { useCallback, useEffect, useRef, useState } from "react";
import { api, describeError } from "../api/client";
import type { CheckupRun } from "../api/types";

/** Often enough that the count moves; the core answers without touching the car. */
const EVERY_MS = 700;

export interface CheckupControl {
  run: CheckupRun | null;
  error: { code: string; message: string } | null;
  /** Start one. `everything` asks every computer whatever was done lately. */
  start: (everything?: boolean) => Promise<void>;
  stop: () => Promise<void>;
}

export function useCheckup(
  connected: boolean,
  sessionId: string | null,
  /** Called once each time a checkup ends. */
  onEnded: (run: CheckupRun) => void,
): CheckupControl {
  const [run, setRun] = useState<CheckupRun | null>(null);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const ended = useRef(onEnded);
  ended.current = onEnded;
  const wasRunning = useRef(false);

  const take = useCallback((next: CheckupRun) => {
    setRun(next);
    if (wasRunning.current && !next.running) ended.current(next);
    wasRunning.current = next.running;
  }, []);

  // A different car, or none: what was on screen is not about this one.
  useEffect(() => {
    let stale = false;
    setError(null);
    if (!connected) {
      setRun(null);
      wasRunning.current = false;
      return;
    }
    api.checkup().then((r) => { if (!stale) take(r); }).catch(() => {});
    return () => { stale = true; };
  }, [connected, sessionId, take]);

  const running = !!run?.running;
  useEffect(() => {
    if (!running) return;
    let stale = false;
    const timer = window.setInterval(() => {
      // A missed answer is asked for again; the checkup itself goes on.
      api.checkup().then((r) => { if (!stale) take(r); }).catch(() => {});
    }, EVERY_MS);
    return () => { stale = true; window.clearInterval(timer); };
  }, [running, take]);

  const start = useCallback(async (everything = false) => {
    setError(null);
    try {
      take(await api.startCheckup(everything));
    } catch (e) {
      setError(describeError(e));
    }
  }, [take]);

  const stop = useCallback(async () => {
    try {
      take(await api.stopCheckup());
    } catch (e) {
      setError(describeError(e));
    }
  }, [take]);

  return { run, error, start, stop };
}
