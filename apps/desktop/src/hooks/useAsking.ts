// How many facts contradict each other and wait for the person.
//
// Asked for now and then rather than pushed: it changes when a sync or the AI
// has looked, which is minutes apart, and never while somebody is watching it.

import { useCallback, useEffect, useState } from "react";
import { api } from "../api/client";

const EVERY_MS = 60_000;

/** Tell every count on screen that something was settled. */
export const askingChanged = () => window.dispatchEvent(new Event("wtfault-asking"));

export function useAsking(ready: boolean): number {
  const [n, setN] = useState(0);
  const load = useCallback(() => {
    api.knowledgeQuestions().then((q) => setN(q.questions.length)).catch(() => {});
  }, []);
  useEffect(() => {
    if (!ready) return;
    load();
    const timer = window.setInterval(load, EVERY_MS);
    window.addEventListener("wtfault-asking", load);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("wtfault-asking", load);
    };
  }, [ready, load]);
  return n;
}
