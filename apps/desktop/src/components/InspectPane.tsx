import {DesktopInspection} from "./DesktopInspection";
import type {Tab} from "./shell/tabs";
// The pre-purchase inspection: one button, then a report a non-mechanic can act on.
//
// Presentation rules, all of them load-bearing:
//
//  * The verdict leads. Someone standing next to a car they might buy wants the
//    answer first and the reasoning second.
//  * Every claim shows where it came from. A measured fault and a guess about
//    what it will cost look different on screen, because they are different.
//  * Costs are shown as bands with their basis attached, never as a figure.
//  * `not_checked` is given the same weight as the findings. A buyer who thinks
//    a clean scan means a sound car has been misled by this screen.

import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { api, describeError } from "../api/client";
import type {
  AgentStatus, CheckupIssue, ClaimSource, Finding, InspectResponse, Report, ScanPurpose, TraceEntry,
} from "../api/types";
import { ErrorBanner, Spinner } from "./primitives";
import { useAgentProgress, type ProgressLine } from "../hooks/useAgentProgress";
import { reportToText } from "./reportText";
import { saveFile, scanFilename, whereSaved } from "./exportFile";
import { CalibrationCard } from "./CalibrationCard";
import { ModuleProbeCard } from "./ModuleProbeCard";
import { MonitorTestsCard } from "./MonitorTestsCard";
import { ReadinessCard } from "./ReadinessCard";
import { PaneIntro } from "../explain";
import { WhereItIs } from "./WhereItIs";
import { ActionMenu, Disclosure, Hint, PhoneActions } from "./phone";
import { Checkup, checkupAction, type CheckupView } from "./Checkup";
import type { CheckupControl } from "../hooks/useCheckup";
import { shapeFor } from "./bodyShape";
import { useIsPhone } from "../hooks/useIsPhone";

/**
 * The verdict, said the way the reader needs to hear it.
 *
 * The same evidence means something different depending on who is asking. "Walk
 * away" is sound advice to someone considering a purchase and meaningless to
 * someone who has owned the truck for six years - they cannot walk away from
 * it, they have to fix it. Only the framing changes; the verdict itself is the
 * agent's and is not touched.
 */
function verdictCopy(
  v: Report["verdict"],
  purpose: ScanPurpose,
): { label: string; tone: string; blurb: string } {
  const owner = purpose !== "buyer";
  switch (v) {
    case "walk_away":
      return {
        label: owner ? "Needs serious attention" : "Walk away",
        tone: "serious",
        blurb: owner
          ? "Serious faults were found. These are worth dealing with before they get more expensive."
          : "Serious faults were found. Do not buy this unless the price already reflects them.",
      };
    case "negotiate":
      return {
        label: owner ? "Worth booking in" : "Negotiate",
        tone: "caution",
        blurb: owner
          ? "Real problems with a knowable cost. None of them is an emergency, but none will fix itself."
          : "Real problems with a knowable cost. Use them to bring the price down.",
      };
    case "looks_sound":
      return {
        label: "Looks sound",
        tone: "ok",
        blurb: owner
          ? "Nothing alarming turned up in what could be checked electronically. That is a good result."
          : "Nothing alarming turned up in what could be checked electronically.",
      };
    default:
      return {
        label: "Inconclusive",
        tone: "info",
        blurb: "Too little could be read to give an answer. That is not the same as good news.",
      };
  }
}

const SOURCE: Record<ClaimSource, { label: string; title: string }> = {
  measured: {
    label: "measured",
    title: "Read from this vehicle in this session. Click the evidence link to see the raw exchange.",
  },
  catalog: {
    label: "code catalog",
    title: "The standard SAE description for this trouble code.",
  },
  model_knowledge: {
    label: "AI general knowledge",
    title:
      "The model's own automotive knowledge. NOT checked against this vehicle or any data this app owns. Treat as a starting point, not a fact.",
  },
};

export function InspectPane({
  checkup,onAskIssue,
  onNavigate,onCount,canRead,
  agent,
  connected,
  onEvidence,
  onOpenSettings,
  onFinished,
  sessionId,
  vin,
  descriptor,
  moduleKey,
}: {
  /** The checkup of the connected car, which this screen opens on. */
  checkup: CheckupControl;
  onAskIssue: (issue: CheckupIssue) => void;
  onNavigate:(t:Tab)=>void;onCount:(n:number)=>void;canRead:boolean;
  agent: AgentStatus | null;
  connected: boolean;
  /** Session to follow for live progress while a run is in flight. */
  sessionId: string | null;
  /** Shown in the exported report so it identifies the vehicle it came from. */
  vin: string | null;
  /** Which adapter produced it. */
  descriptor: string | null;
  /** Module to run the quick readiness check against. */
  moduleKey: string | null;
  onEvidence: (ref: number) => void;
  onOpenSettings: () => void;
  /** The agent reads the vehicle itself, so what the rest of the app knows
      about modules and the VIN is stale once a run completes. */
  onFinished?: () => void;
}) {
  const [result, setResult] = useState<InspectResponse | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [elapsed, setElapsed] = useState(0);
  const [runId, setRunId] = useState(0);
  const [runStartedAt, setRunStartedAt] = useState<Date | null>(null);
  const timer = useRef<number | null>(null);
  const progress = useAgentProgress(sessionId, running, runId);
  const phone = useIsPhone();
  const purpose = agent?.purpose ?? "owner";
  const share = useShareReport(result, vin, descriptor, purpose);

  // A scan is minutes, not seconds. A running clock is the difference between
  // "this is working" and "this has hung".
  useEffect(() => {
    if (running) {
      const started = Date.now();
      timer.current = window.setInterval(() => setElapsed(Math.round((Date.now() - started) / 1000)), 1000);
    } else if (timer.current) {
      window.clearInterval(timer.current);
      timer.current = null;
    }
    return () => {
      if (timer.current) window.clearInterval(timer.current);
    };
  }, [running]);

  const run = useCallback(async () => {
    setRunId((n) => n + 1);
    setRunStartedAt(new Date());
    setRunning(true);
    setError(null);
    setResult(null);
    setElapsed(0);
    try {
      setResult(await api.inspect());
      onFinished?.();
    } catch (e) {
      setError(describeError(e));
    } finally {
      setRunning(false);
    }
  }, [onFinished]);

  const backToChecks = () => { setResult(null); setError(null); share.reset(); };

  const [view, setView] = useState<CheckupView>(null);
  // What was open was about the car that was connected.
  useEffect(() => setView(null), [sessionId]);
  const checkupCard = connected && (
    <Checkup
      control={checkup}
      view={view}
      onView={setView}
      onAsk={onAskIssue}
      onFullScan={() => onNavigate("fullscan")}
    />
  );
  /** The phone's one sticky button on this screen, unless a report is up. */
  const main = checkupAction(checkup, setView);
  const checking = !!checkup.run?.running;
  const overview=!phone&&!running&&!result&&<DesktopInspection key={JSON.stringify([sessionId,moduleKey])}
    top={checkupCard} shape={shapeFor(checkup.run?.name?.body)} {...{moduleKey,descriptor,onNavigate,onCount,canRead,onEvidence}}/>;
  if (!agent?.ready) {
    return (
      <div className="pane">
        {phone && checkupCard}
        {overview}
        <div className="card pc-ai-card">
          <strong>Want it explained in full?</strong>
          <p className="muted">
            An AI model can read the car and write a report, and answer your questions. There is a
            free one. Everything above works without it.
          </p>
          <button onClick={onOpenSettings}>Set up AI</button>
        </div>
        {/* The quick checks are the app's own reads and need no model, so a
            missing model hides only the inspection, not them. */}
        {connected && <QuickChecks moduleKey={moduleKey} onEvidence={onEvidence} phone={phone} />}
        <PhoneActions>
          <button className={checking ? undefined : "primary"} onClick={main.run} disabled={!connected}>
            {main.label}
          </button>
        </PhoneActions>
      </div>
    );
  }

  return (
    <div className="pane">
      {phone && !running && !result && checkupCard}
      {overview}
      {/* On a phone the card below says the same, and "press the button" there
          would point at the checkup's button and not the report's. */}
      {!phone && <PaneIntro kind="concept" id="inspection" />}
      {/* On a phone: one sentence and the cost behind a tap, and the button
          pinned at the bottom instead of in this header. */}
      {phone && !running && !result && (
        <div className="card pc-ai-card">
          <strong>AI report</strong>
          <div className="muted" style={{ marginTop: 2 }}>
            Your AI model reads the vehicle and writes up what it found in plain words.
          </div>
          <button className="pc-ai-run" onClick={() => void run()} disabled={!connected || checking}>
            Write a report
          </button>
          <Disclosure summary="What it costs, and when you need it">
            It spends AI requests, usually 10 to 30. You do not need it to see faults: the checkup
            above reads every computer with no AI at all. Set whether this is your
            vehicle or one you are considering in Settings - it changes what the report is
            written for.
          </Disclosure>
        </div>
      )}
      {!phone && <div className="row" style={{ justifyContent: "space-between", marginBottom: 14 }}>
        <div>
          {/* This was "Full inspection", two tabs along from "Full vehicle
              scan", and nothing said which one spends AI requests. They are
              different things: the scan is the app reading the car, this is a
              model reading it and writing about it. */}
          <strong>AI inspection</strong>
          <div className="faint">
            Your AI model reads the vehicle and writes up what it found in plain words. It
            spends AI requests, usually 10 to 30. You do not need it to see faults: the Full
            scan tab reads every computer with no AI at all. Set whether this is your vehicle
            or one you are considering in Settings - it changes what the report is written for.
          </div>
        </div>
        <div className="row">
          {/* There was no way back from a finished report. The quick checks and
              the Inspect button are replaced by the result and stay replaced,
              so the only route to the pre-inspection screen was to disconnect.
              The report is worth keeping until it is explicitly dismissed, so
              this clears it rather than being a browser-style back button. */}
          {result && !running && (
            <button onClick={backToChecks}>
              Back to checks
            </button>
          )}
          <button onClick={() => void run()} disabled={running || !connected || checking}>
            {running
              ? <Spinner label={`Inspecting… ${elapsed}s`} />
              : result ? "Inspect again" : "Write a report"}
          </button>
        </div>
      </div>}

      {!connected && (
        <div className="banner caution">
          <span className="b-code">not connected</span>
          <span>Connect to a vehicle first — the agent can only report what it can read.</span>
        </div>
      )}

      <ErrorBanner error={error} />

      {/* Two cheap, instant checks worth having before committing to a full
          inspection. Readiness answers "were the codes just cleared to hide
          something?"; the self-test measurements answer "what is wearing out
          that no warning light will mention?". Both are a handful of reads and
          neither needs the model. */}
      {connected && !running && !result && (
        <QuickChecks moduleKey={moduleKey} onEvidence={onEvidence} phone={phone} />
      )}

      {running && <LiveProgress elapsed={elapsed} lines={progress} runId={runId} startedAt={runStartedAt} phone={phone} />}

      {/* After a run, on a phone: what can be done with the result, in a
          menu. Sharing it is the main action and sits at the bottom. */}
      {phone && result && !running && (
        <div className="row pc-report-head">
          <span className="faint">
            {!result.report
              ? "The run ended without a report."
              : purpose === "buyer"
                ? "Send this to a mechanic, or keep it for the seller."
                : "Send this to a mechanic, or keep it for your records."}
          </span>
          <ActionMenu
            title="Report actions"
            items={[
              {
                label: share.copied ? "Copied" : "Copy as text",
                detail: "To paste into a message or a garage's booking form.",
                onSelect: () => void share.copy(),
                hidden: !result.report,
              },
              {
                label: share.showText ? "Hide the text" : "Show the text",
                detail: "The whole report as plain text, to select from.",
                onSelect: () => share.setShowText((v) => !v),
                hidden: !result.report,
              },
              {
                label: "Inspect again",
                detail: "A new run. It spends AI requests again.",
                onSelect: () => void run(),
                disabled: !connected,
                hidden: !result.report,
              },
              {
                label: "Back to checks",
                detail: "Put this report away and show the quick checks.",
                onSelect: backToChecks,
              },
            ]}
          />
        </div>
      )}

      {result && !result.report && (
        <div className="banner serious">
          <span className="b-code">no report</span>
          <div>
            The agent ran {result.steps} steps but did not produce a report
            {result.truncated ? " before running out of them" : ""}. This usually means the model
            is too small for the job — try a stronger one in Settings.
            {result.text && <div className="faint" style={{ marginTop: 6 }}>{result.text}</div>}
          </div>
        </div>
      )}

      {/* A truncated run still returns a report, assembled from evidence alone.
          It must not be read as a finished assessment, so it is labelled before
          the verdict rather than after it. */}
      {result?.truncated && result.report && (
        <div className="banner serious">
          <span className="b-code">unfinished</span>
          <div>
            The agent used all {result.steps} steps without reaching a conclusion. What follows is
            the raw evidence it had gathered, with the standard description of each code — not a
            diagnosis, and not graded for severity. Run it again, or use a stronger model or a
            larger step budget in Settings.
          </div>
        </div>
      )}

      {result?.report && (
        <>
          {phone ? <ShareStatus share={share} /> : <ShareReport share={share} />}
          <ReportView
            report={result.report}
            meta={result}
            onEvidence={onEvidence}
            purpose={purpose}
            phone={phone}
          />
        </>
      )}

      <PhoneActions>
        {running ? (
          <button className="primary" disabled>
            <Spinner label={`Inspecting… ${elapsed}s`} />
          </button>
        ) : result?.report ? (
          // On a phone, saving a file opens the share sheet: that is what
          // "save" means there, so the button says so.
          <button className="primary" onClick={() => void share.save()} disabled={share.saving}>
            {share.saving ? <Spinner label="Opening" /> : "Share report"}
          </button>
        ) : (
          <button
            className={checking && !result ? undefined : "primary"}
            onClick={() => (result ? void run() : main.run())}
            disabled={!connected}
          >
            {result ? "Inspect again" : main.label}
          </button>
        )}
      </PhoneActions>
    </div>
  );
}

/**
 * Get the report out of the window.
 *
 * Handoff section 1 asks for "a mechanic-style report I can send to a shop", and
 * there was no way to do that at all. Plain text because it has to survive being
 * pasted into a text message or a garage's booking form.
 */
/** Reads worth having before, or without, a full inspection. */
function QuickChecks({
  moduleKey,
  onEvidence,
  phone = false,
}: {
  moduleKey: string | null;
  onEvidence: (ref: number) => void;
  phone?: boolean;
}) {
  if (phone) {
    // Two checks anyone buying a car wants, each one line until opened. The
    // module's software and its diagnostic sessions are for somebody who
    // already knows why they want them, so they wait behind one more tap.
    if (!moduleKey) return null;
    return (
      <div className="section pc-quick">
        <h2>Quick checks</h2>
        <ReadinessCard moduleKey={moduleKey} onEvidence={onEvidence} />
        <MonitorTestsCard moduleKey={moduleKey} onEvidence={onEvidence} />
        <Disclosure summary="Advanced checks" className="pc-advanced">
          <CalibrationCard moduleKey={moduleKey} onEvidence={onEvidence} />
          <ModuleProbeCard moduleKey={moduleKey} />
        </Disclosure>
      </div>
    );
  }
  return (
    <>
      <ReadinessCard moduleKey={moduleKey} onEvidence={onEvidence} />
      <MonitorTestsCard moduleKey={moduleKey} onEvidence={onEvidence} />
      <CalibrationCard moduleKey={moduleKey} onEvidence={onEvidence} />
      <ModuleProbeCard moduleKey={moduleKey} />
    </>
  );
}

type Share = ReturnType<typeof useShareReport>;

/** Copy, save and show-as-text for a finished report, shared by both layouts. */
function useShareReport(
  result: InspectResponse | null,
  vin: string | null,
  descriptor: string | null,
  purpose: ScanPurpose,
) {
  const [copied, setCopied] = useState(false);
  const [showText, setShowText] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  // A new run is a new report: what was said about the last one goes with it.
  useEffect(() => {
    setCopied(false);
    setShowText(false);
    setSaved(null);
    setSaveError(null);
  }, [result]);

  const text = () => (result ? reportToText(result, { vin, descriptor }, purpose) : "");

  async function copy() {
    try {
      await navigator.clipboard.writeText(text());
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2500);
    } catch {
      // Clipboard access can be refused. Falling back to a selectable textarea
      // is better than a button that silently does nothing.
      setShowText(true);
    }
  }

  async function save() {
    setSaving(true);
    setSaveError(null);
    try {
      const r = await saveFile(scanFilename("report", vin, "txt"), text());
      setSaved(whereSaved(r));
    } catch (e) {
      // Said out loud. The previous version failed silently, which is the one
      // outcome a save button must never have.
      setSaveError(describeError(e).message);
    } finally {
      setSaving(false);
    }
  }

  function reset() {
    setShowText(false);
    setSaved(null);
    setSaveError(null);
  }

  return { text, copy, save, reset, copied, showText, setShowText, saving, saved, saveError };
}

function ShareReport({ share }: { share: Share }) {
  const { copy, save, copied, showText, setShowText, saving } = share;
  return (
    <div className="card">
      <div className="row" style={{ justifyContent: "space-between" }}>
        <span className="faint">Send this to a mechanic, or keep it for your records.</span>
        <div className="row">
          <button onClick={() => void copy()}>{copied ? "Copied" : "Copy as text"}</button>
          <button
            disabled={saving}
            onClick={() => void save()}
            title="Save the report into your Downloads folder. To make a PDF, open it and print to PDF - the result is better than anything this app would generate."
          >
            {saving ? <Spinner label="Saving" /> : "Save as file"}
          </button>
          <button onClick={() => setShowText((v) => !v)}>
            {showText ? "Hide" : "Show text"}
          </button>
        </div>
      </div>
      <ShareStatus share={share} bare />
    </div>
  );
}

/** Where the report went, or why it did not, and the text when asked for. */
function ShareStatus({ share, bare = false }: { share: Share; bare?: boolean }) {
  const { text, copied, showText, saved, saveError } = share;
  // On a phone this is all that is left of the card above the report, so it
  // only takes room when there is something to say.
  const phoneCopied = !bare && copied;
  if (!bare && !saved && !saveError && !showText && !phoneCopied) return null;
  const body = (
    <>
      {phoneCopied && (
        <div className="banner info" style={{ marginTop: 10, marginBottom: 0 }}>
          <span className="b-code">copied</span>
          <span>The report is on the clipboard.</span>
        </div>
      )}
      {saved && (
        <div className="banner info" style={{ marginTop: 10, marginBottom: 0 }}>
          <span className="b-code">saved</span>
          <span className="mono" style={{ fontSize: 12, wordBreak: "break-all" }}>{saved}</span>
        </div>
      )}
      {saveError && (
        <div className="banner error" style={{ marginTop: 10, marginBottom: 0 }}>
          <span className="b-code">not saved</span>
          <span>{saveError}</span>
        </div>
      )}
      {showText && (
        <textarea
          readOnly
          value={text()}
          onFocus={(e) => e.currentTarget.select()}
          style={{
            width: "100%",
            height: 260,
            marginTop: 10,
            background: "var(--bg-inset)",
            color: "var(--text)",
            border: "1px solid var(--line)",
            borderRadius: 6,
            padding: 10,
            fontFamily: "var(--mono)",
            fontSize: 12,
          }}
        />
      )}
    </>
  );
  return bare ? body : <div className="pc-share-status">{body}</div>;
}

function LiveProgress({
  elapsed,
  lines,
  runId,
  startedAt,
  phone = false,
}: {
  elapsed: number;
  lines: ProgressLine[];
  runId: number;
  startedAt: Date | null;
  phone?: boolean;
}) {
  const mins = Math.floor(elapsed / 60);
  const clock = mins ? `${mins}m ${elapsed % 60}s` : `${elapsed}s`;
  const last = lines[lines.length - 1];

  if (phone) {
    // The clock and the one step it is on, large enough to read at arm's
    // length beside a car. Every step so far is one tap away.
    const now = !last ? "Starting up…" : last.done ? "Thinking about what it just read…" : last.text;
    return (
      <div className="card pc-progress">
        <Spinner label={`Inspecting — ${clock}`} />
        <div className="pc-progress-now">{now}</div>
        {startedAt && (
          <div className="faint pc-small">
            Run {runId}, started {startedAt.toLocaleTimeString()}
          </div>
        )}
        {lines.length > 0 && (
          <Disclosure summary={`Steps so far (${lines.length})`}>
            <div className="events pc-steps">
              {lines.map((l) => (
                <div key={l.seq} className="pc-step">
                  <span style={{ color: l.done ? (l.ok ? "var(--ok)" : "var(--caution)") : "var(--text-faint)" }}>
                    {l.done ? (l.ok ? "✓" : "!") : "·"}
                  </span>
                  <span className={l.done ? "faint" : ""}>{l.text}</span>
                </div>
              ))}
            </div>
          </Disclosure>
        )}
        <Disclosure summary="Why does it take this long?">
          Reads take milliseconds; the waiting is the model deciding what to check next. A local
          model takes several minutes, a hosted one under a minute. You can switch tabs — this
          keeps running.
        </Disclosure>
      </div>
    );
  }

  return (
    <div className="card">
      <Spinner label={`Inspecting — ${clock}`} />

      {/* Naming the current step is the difference between "working" and
          "hung". Between tool calls the model is thinking, which on local
          hardware is most of the time, so that is said rather than left as a
          silent gap. */}
      {startedAt && (
        <div className="faint" style={{ marginTop: 6, fontSize: 12 }}>
          Run {runId}, started {startedAt.toLocaleTimeString()}
        </div>
      )}
      <div style={{ marginTop: 10 }}>
        {lines.length === 0 ? (
          <span className="muted">Starting up…</span>
        ) : (
          <div className="events">
            {lines.map((l) => (
              <div key={l.seq} className="row" style={{ gap: 8, padding: "2px 0" }}>
                <span style={{ width: 14, color: l.done ? (l.ok ? "var(--ok)" : "var(--caution)") : "var(--text-faint)" }}>
                  {l.done ? (l.ok ? "✓" : "!") : "·"}
                </span>
                <span className={l.done ? "faint" : ""}>{l.text}</span>
              </div>
            ))}
          </div>
        )}
        {last?.done && (
          <div className="faint" style={{ marginTop: 6 }}>
            Thinking about what it just read…
          </div>
        )}
      </div>

      <div className="faint" style={{ marginTop: 10 }}>
        Reads take milliseconds; the waiting is the model deciding what to check next. A local
        model takes several minutes, a hosted one under a minute. You can switch tabs — this
        keeps running.
      </div>
    </div>
  );
}

function ReportView({
  report,
  meta,
  onEvidence,
  purpose,
  phone = false,
}: {
  report: Report;
  meta: InspectResponse;
  onEvidence: (ref: number) => void;
  purpose: ScanPurpose;
  phone?: boolean;
}) {
  const v = verdictCopy(report.verdict, purpose);
  const costs = [...(report.findings ?? []), ...(report.watch_items ?? [])]
    .map((f) => f.estimated_cost)
    .filter((c): c is NonNullable<typeof c> => !!c);
  const band = costs.length
    ? {
        low: costs.reduce((s, c) => s + c.low, 0),
        high: costs.reduce((s, c) => s + c.high, 0),
        currency: costs[0].currency,
      }
    : null;

  return (
    <>
      <div className="card" style={{ borderLeft: `3px solid var(--${v.tone})` }}>
        <div className="row" style={{ gap: 10 }}>
          <span className="value-big" style={{ color: `var(--${v.tone})`, fontSize: 18 }}>
            {v.label}
          </span>
        </div>
        <div style={{ fontSize: 16, marginTop: 6 }}>{report.headline}</div>
        <p className="muted" style={{ marginBottom: 0 }}>{report.summary}</p>
        {/* "Inconclusive" covers two different situations and the wrong gloss
            contradicts what is on screen: a scan that read nothing, and one that
            found real faults but could not see enough to judge the whole
            vehicle. Printing "too little could be read" directly above three
            serious findings reads as a bug. */}
        <div className="faint" style={{ marginTop: 8 }}>
          {report.verdict === "inconclusive" && report.findings?.length
            ? "Faults were found, but not enough of the vehicle could be read to judge it overall. Treat the findings below as real and the absence of others as unknown."
            : v.blurb}
        </div>
      </div>

      {band && phone && (
        // The figure, the marker that it is the AI's guess, and the full
        // caveat one tap away.
        <div className="card pc-band">
          <div className="faint">Rough total, if everything found were fixed</div>
          <div className="row" style={{ justifyContent: "space-between", marginTop: 4 }}>
            <span className="value-big">
              {band.currency} {Math.round(band.low)}–{Math.round(band.high)}
            </span>
            <span className="tag unverified">AI estimate</span>
          </div>
          <Disclosure summary="Not a quote: what this figure is">
            These figures are the AI&apos;s general knowledge, not a quote and not measured from
            this vehicle. Use them to know roughly what you are looking at, then get a real quote.
          </Disclosure>
        </div>
      )}
      {band && !phone && (
        <div className="card">
          <div className="row" style={{ justifyContent: "space-between" }}>
            <span className="faint">Rough total, if everything found were fixed</span>
            <span className="value-big">
              {band.currency} {Math.round(band.low)}–{Math.round(band.high)}
            </span>
          </div>
          <div className="banner caution" style={{ marginTop: 8, marginBottom: 0 }}>
            <span className="b-code">estimate</span>
            <span>
              These figures are the AI&apos;s general knowledge, not a quote and not measured from
              this vehicle. Use them to know roughly what you are looking at, then get a real quote.
            </span>
          </div>
        </div>
      )}

      {/* Always rendered, even when empty. A report with a verdict and no
          findings must not look like a complete report with nothing wrong —
          it means the model summarised without itemising, which is a different
          thing and the reader needs to know which they are looking at. */}
      <div className="section" style={{ marginTop: 20 }}>
        <h2>What was found</h2>
        {report.findings?.length ? (
          report.findings.map((f, i) => (
            <FindingCard key={i} finding={f} onEvidence={onEvidence} phone={phone} />
          ))
        ) : (
          <div className="banner caution">
            <span className="b-code">no findings</span>
            <span>
              The model wrote a summary but did not list any specific findings. Read the summary
              above with that in mind, check the Codes tab for what was actually read, and
              consider a stronger model in Settings.
            </span>
          </div>
        )}
      </div>

      {!!report.watch_items?.length && (
        <ReportPart phone={phone} title="Likely to need attention later" count={report.watch_items.length}>
          <div className="banner caution">
            <span className="b-code">prediction</span>
            <span>
              Nothing below was observed failing. These are the AI&apos;s expectations for a vehicle
              in this condition, and it has no service history for this one.
            </span>
          </div>
          {report.watch_items.map((f, i) => (
            <FindingCard key={i} finding={f} onEvidence={onEvidence} phone={phone} />
          ))}
        </ReportPart>
      )}

      {/* Open on a phone too: the file header gives this the same weight as
          the findings, because a clean scan read as a sound car is the
          mistake this report exists to prevent. */}
      {!!report.not_checked?.length && (
        <ReportPart phone={phone} title="What this scan could not check" count={report.not_checked.length} defaultOpen>
          <div className="card">
            <ul className="caveats">
              {report.not_checked.map((n, i) => <li key={i}>{n}</li>)}
            </ul>
            <div className="faint" style={{ marginTop: 6 }}>
              A plug-in scan reads electronics. It cannot see brakes, tyres, suspension, rust, or
              gearbox wear. A clean report here is not a clean bill of health.
            </div>
          </div>
        </ReportPart>
      )}

      {!!report.next_steps?.length && (
        <ReportPart phone={phone} title="What to do next" count={report.next_steps.length}>
          <div className="card">
            <ol style={{ margin: 0, paddingLeft: 20 }}>
              {report.next_steps.map((s, i) => <li key={i} style={{ marginBottom: 4 }}>{s}</li>)}
            </ol>
          </div>
        </ReportPart>
      )}

      <ReportPart phone={phone} title="How this was produced">
        <div className="card">
          <div className="provenance" style={{ marginTop: 0 }}>
            <span>{meta.steps} steps</span>
            <span>{meta.usage.input_tokens.toLocaleString()} tokens in</span>
            <span>{meta.usage.output_tokens.toLocaleString()} out</span>
            {meta.truncated && <span className="tag unverified">stopped early</span>}
          </div>
          <TraceList trace={meta.trace} onEvidence={onEvidence} />
        </div>
      </ReportPart>
    </>
  );
}

/**
 * A part of the report after the findings. On desktop a titled section as it
 * always was; on a phone a disclosure, so the verdict and the findings are
 * the screen and the rest is a list of things to open. The title carries the
 * count, so a folded "could not check (6)" still says there is something there.
 */
function ReportPart({
  phone,
  title,
  count,
  children,
  defaultOpen = false,
}: {
  phone: boolean;
  title: string;
  count?: number;
  children: ReactNode;
  defaultOpen?: boolean;
}) {
  if (phone) {
    return (
      <Disclosure summary={count != null ? `${title} (${count})` : title} className="pc-report-part" defaultOpen={defaultOpen}>
        {children}
      </Disclosure>
    );
  }
  return (
    <div className="section">
      <h2>{title}</h2>
      {children}
    </div>
  );
}

function FindingCard({
  finding,
  onEvidence,
  phone = false,
}: {
  finding: Finding;
  onEvidence: (ref: number) => void;
  phone?: boolean;
}) {
  const src = SOURCE[finding.source] ?? SOURCE.model_knowledge;
  const tone =
    finding.severity === "critical" || finding.severity === "serious"
      ? "serious"
      : finding.severity === "caution"
        ? "caution"
        : "info";

  return (
    <div className="card pc-finding" style={{ borderLeft: `3px solid var(--${tone})` }}>
      {phone ? (
        // Title on its own line, then the tags, then what the source tag
        // means: on a touch screen its tooltip was never seen, and "AI
        // general knowledge" without "not checked against this vehicle" is
        // exactly the confusion the tag is there to prevent.
        <>
          <strong className="pc-finding-title">{finding.title}</strong>
          <div className="row pc-finding-tags">
            <span className={`tag ${finding.severity === "info" ? "" : "confirmed"}`}>
              {finding.severity}
            </span>
            <span className={`tag ${finding.source === "model_knowledge" ? "unverified" : ""}`}>
              {src.label}
            </span>
            <Hint label={`What "${src.label}" means`}>{src.title}</Hint>
          </div>
        </>
      ) : (
      <div className="row" style={{ justifyContent: "space-between" }}>
        <strong>{finding.title}</strong>
        <div className="row">
          <span className={`tag ${finding.severity === "info" ? "" : "confirmed"}`}>
            {finding.severity}
          </span>
          <span
            className={`tag ${finding.source === "model_knowledge" ? "unverified" : ""}`}
            title={src.title}
          >
            {src.label}
          </span>
        </div>
      </div>
      )}

      <p style={{ marginBottom: 0 }}>{finding.plain_english}</p>

      {finding.what_to_do && (
        <div style={{ marginTop: 8 }}>
          <span className="faint">What to do: </span>
          {finding.what_to_do}
        </div>
      )}

      {/* From the code the finding cites, by the app's own tables. The model
          did not say where this is and was not asked. */}
      {finding.location && (
        <div style={{ marginTop: 10 }}>
          <WhereItIs placed={finding.location} what={finding.title} />
        </div>
      )}

      {finding.estimated_cost && (
        <div style={{ marginTop: 8 }}>
          <span className="faint">Rough cost: </span>
          <span className="mono">
            {finding.estimated_cost.currency} {Math.round(finding.estimated_cost.low)}–
            {Math.round(finding.estimated_cost.high)}
          </span>
          <div className="faint pc-small" style={{ fontSize: 12 }}>{finding.estimated_cost.basis}</div>
        </div>
      )}

      {(!!finding.evidence?.length || !!finding.evidence_refs?.length) && (
        <div className="provenance">
          {finding.evidence?.map((e, i) => <span key={i}>{e}</span>)}
          {finding.evidence_refs?.map((r) => (
            <button key={r} className="ev" onClick={() => onEvidence(r)}>
              evidence #{r}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function TraceList({
  trace,
  onEvidence,
}: {
  trace: TraceEntry[];
  onEvidence: (ref: number) => void;
}) {
  if (!trace.length) return null;
  const reads = trace.filter((e) => e.type === "tool").length;
  return (
    // Collapsed, because it grew with the vehicle.
    //
    // A truck with two buses answers with thirty-six modules, and the agent's
    // working — every call, its arguments as raw JSON, every result — ran to
    // hundreds of lines pinned to the end of the report. Somebody looking for
    // what to do about their truck had to scroll past all of it.
    //
    // It is not deleted, and it is not summarised. It is one click away here,
    // the flight recorder holds the same record in full, and since 0.3.8 so
    // does the log file. Evidence nobody can find is not evidence; evidence
    // between somebody and their answer is not either.
    <details style={{ marginTop: 8 }} className="pc-trace pc-fold">
      <summary className="faint" style={{ cursor: "pointer", fontSize: 12 }}>
        every read the assistant made ({reads})
      </summary>
      <div className="events" style={{ marginTop: 8 }}>
      {trace.map((e, i) => {
        if (e.type === "thinking") {
          return (
            <div key={i} style={{ padding: "4px 0", color: "var(--text-dim)" }}>
              {e.text}
            </div>
          );
        }
        // Shown with the answer it fed, under "What each mechanic said".
        if (e.type === "council_opinion") return null;
        if (e.type === "tool") {
          return (
            <div key={i} style={{ padding: "2px 0" }}>
              <span className="kind">{e.name}</span>{" "}
              <span className="faint pc-json">{JSON.stringify(e.arguments)}</span>
            </div>
          );
        }
        return (
          <div key={i} style={{ padding: "2px 0 6px 12px" }}>
            <span className={e.success ? "faint" : "cls-bus_error"}>
              {e.success ? "ok" : "failed"}
            </span>
            {e.evidence_ref != null && (
              <button className="ev" style={{ marginLeft: 8 }} onClick={() => onEvidence(e.evidence_ref!)}>
                evidence #{e.evidence_ref}
              </button>
            )}
          </div>
        );
      })}
      </div>
    </details>
  );
}
