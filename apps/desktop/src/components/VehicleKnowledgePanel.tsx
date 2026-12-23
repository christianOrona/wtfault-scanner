// What this application has established about the vehicle in front of it.
//
// Distinct from every other screen here, which show what the vehicle *said*.
// This shows what was concluded from it, including the conclusions that were
// negative — and those come first.
//
// # Why ruled-out leads
//
// "This does not work on this vehicle" is the expensive finding. Nothing
// suggests it in advance, it costs a session on a real truck to learn, and it
// is the one most easily lost. A 2019 F-250 spent two evenings establishing
// that a documented mirror-fold mapping does nothing on it; a panel that
// buried that under a list of successes would invite somebody to spend a third.
//
// # Why it lives on this screen
//
// "Settings on the car" is where somebody asks what this vehicle can be made to
// do. What it has already been shown *not* to do belongs in the same place, or
// the screen keeps offering things that have been tried and did not work.

import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api/client";
import type { Contribution, VehicleFinding } from "../api/types";
import { CarKnowledge } from "./CarKnowledge";
import { Sheet } from "./phone";
import { sendsUnencrypted } from "./ProblemReport";

/** Order: what was ruled out, then what holds, then what was merely seen. */
const RANK: Record<string, number> = { ruled_out: 0, established: 1, observed: 2 };

const LABEL: Record<string, string> = {
  ruled_out: "ruled out",
  established: "established",
  observed: "observed",
};

export function VehicleKnowledgePanel({
  onLoaded,
}: {
  /** Told what was found, so a screen that folds this panel away can still
   *  say in its summary how much was ruled out. */
  onLoaded?: (findings: VehicleFinding[]) => void;
} = {}) {
  const [findings, setFindings] = useState<VehicleFinding[] | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [history, setHistory] = useState(false);
  const [sharing, setSharing] = useState<Contribution | null>(null);
  const [shareSaid, setShareSaid] = useState<string | null>(null);
  const [shareSending, setShareSending] = useState(false);

  // Assembled by the core with the VIN left out, so the text on screen is the
  // text that would be sent. Nothing leaves until Send is pressed.
  const openShare = useCallback(async () => {
    setShareSaid(null);
    try {
      setSharing(await api.contribution());
    } catch (e) {
      setShareSaid(e instanceof Error ? e.message : "could not assemble it");
    }
  }, []);

  const sendShare = useCallback(async () => {
    if (!sharing || shareSending) return;
    setShareSending(true);
    try {
      const outcome = await api.supportSend(sharing.text);
      setShareSaid(
        outcome.sent
          ? `Sent${outcome.reference ? `, reference ${outcome.reference}` : ""}. Thank you.`
          : `Not sent: ${outcome.reason ?? "unknown reason"}. You can still copy it.`,
      );
    } catch (e) {
      setShareSaid(`Not sent: ${e instanceof Error ? e.message : "the app could not try"}.`);
    } finally {
      setShareSending(false);
    }
  }, [sharing, shareSending]);

  const loaded = useRef(onLoaded);
  loaded.current = onLoaded;

  const load = useCallback(async () => {
    try {
      const k = await api.vehicleKnowledge();
      setFindings(k.findings ?? []);
      loaded.current?.(k.findings ?? []);
    } catch {
      // Nothing connected, or nothing known. Either way this panel has nothing
      // to say and says nothing, rather than reporting its own failure on a
      // screen about the vehicle.
      setFindings(null);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  if (!findings || findings.length === 0) return null;

  const sorted = [...findings].sort(
    (a, b) => (RANK[a.outcome] ?? 3) - (RANK[b.outcome] ?? 3),
  );
  const ruledOut = sorted.filter((f) => f.outcome === "ruled_out").length;
  const shown = expanded ? sorted : sorted.slice(0, 4);

  return (
    <div className="card vehicle-knowledge" style={{ marginBottom: 12 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <strong>What has been established about this vehicle</strong>
        <span className="faint vk-small" style={{ fontSize: 11 }}>
          {findings.length} finding{findings.length === 1 ? "" : "s"}
          {ruledOut > 0 && `, ${ruledOut} ruled out`}
        </span>
      </div>
      <p className="faint vk-small" style={{ fontSize: 11, margin: "6px 0 10px" }}>
        Measured on this vehicle rather than shipped with the app. It is kept
        against the VIN, so another vehicle gets its own.
      </p>

      <div className="knowledge-list">
        {shown.map((f, i) => (
          <div className="knowledge-item" key={`${f.subject}-${i}`}>
            <span className={`knowledge-mark ${f.outcome}`}>{LABEL[f.outcome] ?? f.outcome}</span>
            <div style={{ minWidth: 0 }}>
              <div className="knowledge-claim">{f.claim}</div>
              {/* The evidence, always. A claim nobody can attribute is one
                  somebody will repeat without being able to say why. */}
              <div className="knowledge-evidence">{f.evidence}</div>
            </div>
          </div>
        ))}
      </div>

      <div className="row" style={{ marginTop: 8, gap: 8 }}>
        {sorted.length > 4 && (
          <button onClick={() => setExpanded((e) => !e)}>
            {expanded ? "show less" : `show all ${sorted.length}`}
          </button>
        )}
        <button onClick={() => setHistory(true)}>History and changes</button>
        <button onClick={() => (sharing ? setSharing(null) : void openShare())}>
          {sharing ? "close" : "Share what this vehicle taught"}
        </button>
      </div>

      <Sheet open={history} onClose={() => setHistory(false)} title="What is known about this car" tall>
        <CarKnowledge onChanged={() => void load()} />
      </Sheet>

      {sharing && (
        <div style={{ marginTop: 10 }}>
          <p className="faint vk-small" style={{ fontSize: 11, margin: "0 0 6px" }}>
            What was measured here and is not already published, for the next
            owner of the same model. The vehicle is named by make, model and
            year; its VIN is not included
            {sharing.withheld.length > 0 ? ` (taken out: ${sharing.withheld.join("; ")})` : ""}.
          </p>
          {/* What was dropped, and why, so nothing disappears unexplained. */}
          {(sharing.already_published?.length ?? 0) > 0 && (
            <details className="faint vk-small" style={{ fontSize: 11, margin: "0 0 6px" }}>
              <summary>
                {sharing.already_published!.length} left out: already published for this model
              </summary>
              <ul style={{ margin: "4px 0 0", paddingLeft: 18 }}>
                {sharing.already_published!.map((p) => (
                  <li key={p.subject}>
                    {p.claim} <span className="faint">(in {p.source})</span>
                  </li>
                ))}
              </ul>
            </details>
          )}
          {sharing.findings === 0 && (
            <p className="faint vk-small" style={{ fontSize: 11, margin: "0 0 6px" }}>
              Nothing new to share: everything measured here is already published.
            </p>
          )}
          <div className="row" style={{ gap: 8 }}>
            {sharing.send_to && sharing.findings > 0 && (
              <button className="primary" onClick={() => void sendShare()} disabled={shareSending}>
                {shareSending ? "Sending…" : `Send to ${new URL(sharing.send_to).host}`}
              </button>
            )}
            <button
              onClick={() =>
                void navigator.clipboard
                  .writeText(sharing.text)
                  .then(() => setShareSaid("Copied."))
                  .catch(() => setShareSaid("Could not reach the clipboard; select the text below."))
              }
            >
              Copy
            </button>
          </div>
          {sharing.send_to && sharing.findings > 0 && sendsUnencrypted(sharing.send_to) && (
            <div className="faint vk-small" style={{ fontSize: 11, marginTop: 4 }}>
              What is sent to {sharing.send_to} is not encrypted on the way.
            </div>
          )}
          {shareSaid && <div className="faint vk-small" style={{ fontSize: 11, marginTop: 4 }}>{shareSaid}</div>}
          <pre className="report-text">{sharing.text}</pre>
        </div>
      )}
    </div>
  );
}
