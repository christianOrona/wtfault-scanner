// What a car gets when it is connected: a checkup that runs by itself, one
// answer, and one thing to do next.
//
// The core decides everything said here: what is wrong, what matters first and
// what to do about it (core/diagnostics/src/checkup.rs). This draws it. So the
// answer is the same with no AI set up, and the same twice.
//
// Laid out by docs/PHONE-UI.md: the answer first, detail a tap away, one main
// action. On a phone that action is the screen's sticky button, which
// InspectPane draws, because it has to be the pane's own child.

import type { CheckupExtra, CheckupIssue, CheckupRun, CheckupStep, Recall } from "../api/types";
import type { CheckupControl } from "../hooks/useCheckup";
import { useIsPhone } from "../hooks/useIsPhone";
import { useExplain } from "../explain";
import { Glyph, instrument, scale } from "./Instruments";
import { ActionMenu, Disclosure, Hint, Sheet } from "./phone";
import { ErrorBanner } from "./primitives";
import { ShareCheckup } from "./ShareCheckup";
import { shapeFor } from "./bodyShape";
import { WhereItIs } from "./WhereItIs";

const NHTSA_CHECK = "https://www.nhtsa.gov/recalls";

/** What is open over the checkup. One at a time. */
export type CheckupView = { issue: CheckupIssue } | "recalls" | "share" | null;

/** The one main action, worked out from where the checkup stands. */
export function checkupAction(
  control: CheckupControl,
  open: (view: CheckupView) => void,
): { label: string; run: () => void } {
  const { run, start, stop } = control;
  if (run?.running) return { label: "Stop", run: () => void stop() };
  const top = run?.summary?.issues[0];
  if (top && top.standing === "active") {
    return { label: "What to do", run: () => open({ issue: top }) };
  }
  if (!run?.summary) {
    return { label: run?.problem ? "Try again" : "Check my car", run: () => void start() };
  }
  if (!run.summary.complete) {
    return { label: "Check every computer", run: () => void start(true) };
  }
  return { label: "Share result", run: () => open("share") };
}

/** Miles, psi and Fahrenheit for a phone or computer set up for the US. */
const US = typeof navigator !== "undefined" && /-US$/i.test(navigator.language);

function day(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime())
    ? iso
    : d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/* ------------------------------------------------------------------ */
/* running                                                             */
/* ------------------------------------------------------------------ */

/** How much of the time each step takes, roughly. Asking every computer is
 *  most of it, and is the one step that knows how far it has got. */
const SHARE: Record<string, number> = {
  identify: 0.06, lookup: 0.08, codes: 0.14, computers: 0.6, extras: 0.12,
};

function progress(run: CheckupRun): number {
  let done = 0;
  for (const s of run.steps) {
    const share = SHARE[s.id] ?? 0;
    if (s.state === "running") {
      const scan = s.id === "computers" ? run.scan : null;
      if (scan && scan.to_ask > 0) {
        const part = Math.min(1, scan.asked / scan.to_ask);
        const onBus = scan.reading ? 0.7 + 0.3 * part : 0.7 * part;
        done += share * ((scan.bus - 1 + onBus) / Math.max(1, scan.buses));
      }
    } else if (s.state !== "waiting") {
      done += share;
    }
  }
  return Math.min(1, done);
}

function stepDetail(s: CheckupStep, run: CheckupRun): string | null {
  const scan = run.scan;
  if (s.id === "computers" && s.state === "running" && scan) {
    return scan.reading
      ? `Reading fault lists, ${scan.asked} of ${scan.to_ask}`
      : `${scan.found} answered so far`;
  }
  return s.detail;
}

function StepMark({ state }: { state: CheckupStep["state"] }) {
  if (state === "running") return <span className="spin" aria-hidden="true" />;
  const name = state === "done" ? "check" : state === "failed" ? "alert" : "clock";
  return <Glyph name={name} size={20} />;
}

const SAID: Record<CheckupStep["state"], string> = {
  waiting: "waiting", running: "in progress", done: "done", skipped: "skipped", failed: "did not work",
};

function Steps({ run }: { run: CheckupRun }) {
  return (
    <ol className="ck-steps">
      {run.steps.map((s) => (
        <li key={s.id} className={`ck-step ${s.state}`}>
          <StepMark state={s.state} />
          <div>
            <span>{s.label}</span>
            <span className="sr-only">, {SAID[s.state]}</span>
            {stepDetail(s, run) && <small>{stepDetail(s, run)}</small>}
          </div>
        </li>
      ))}
    </ol>
  );
}

/* ------------------------------------------------------------------ */
/* the answer                                                          */
/* ------------------------------------------------------------------ */

const STANDING: Record<CheckupIssue["standing"], { label: string; tag: string }> = {
  active: { label: "active now", tag: "confirmed" },
  pending: { label: "seen once", tag: "pending" },
  stored: { label: "old note", tag: "" },
};

function Tags({ issue }: { issue: CheckupIssue }) {
  const s = STANDING[issue.standing];
  return (
    <span className="ck-tags">
      <span className="mono">{issue.code}</span>
      <span className={`tag ${s.tag}`}>{s.label}</span>
      {issue.new && <span className="tag level">new</span>}
      {issue.read_earlier && <span className="tag">read {day(issue.read_earlier)}</span>}
    </span>
  );
}

const MARK: Record<string, string> = { ok: "check", info: "clock", caution: "alert", serious: "alert" };

function IssueRow({ issue, onOpen }: { issue: CheckupIssue; onOpen: () => void }) {
  return (
    <button className="ck-row" onClick={onOpen}>
      <span className="ck-row-text">
        <strong>{issue.title}</strong>
        <Tags issue={issue} />
      </span>
      <Glyph name="next" size={18} />
    </button>
  );
}

function Extras({ extras }: { extras: CheckupExtra[] }) {
  return (
    <div className="card ck-extras">
      <h3>
        This car also tells us
        <Hint label="Where these come from">
          These readings are not part of the standard every car follows. Other owners worked them
          out and shared them through OBDb, so compare one with your dash before relying on it.
        </Hint>
      </h3>
      <dl className="ck-values">
        {extras.map((e) => {
          const s = scale(e.unit, US);
          const n = s.show(e.value);
          return (
            <div key={e.id}>
              <dt><Glyph name={instrument(e.signal_id.toLowerCase())[0]} size={18} />{e.name}</dt>
              <dd>
                {(Math.abs(n) >= 20 ? Math.round(n) : Math.round(n * 10) / 10).toLocaleString()}{" "}
                <small>{s.label}</small>
              </dd>
            </div>
          );
        })}
      </dl>
    </div>
  );
}

function recallLine(recalls: Recall[]): string {
  const n = recalls.length;
  return `${n} recall${n === 1 ? "" : "s"} for cars like this one`;
}

export function Checkup({
  control,
  view,
  onView,
  onAsk,
  onFullScan,
}: {
  control: CheckupControl;
  view: CheckupView;
  onView: (view: CheckupView) => void;
  /** Ask the assistant about one problem. */
  onAsk: (issue: CheckupIssue) => void;
  /** The list of every computer and its codes. */
  onFullScan: () => void;
}) {
  const phone = useIsPhone();
  const { easy } = useExplain();
  const { run, error } = control;
  if (!run) return <ErrorBanner error={error} />;

  const summary = run.summary;
  const action = checkupAction(control, onView);
  const car = run.name?.text ?? "Your car";
  const [top, ...rest] = summary?.issues ?? [];
  const recalls = run.recalls?.recalls ?? [];
  const parkIt = recalls.some((r) => r.do_not_drive);

  return (
    <section className="ck" aria-label="Checkup">
      <header className="ck-head">
        <div>
          <h2>{car}</h2>
          {run.name?.detail && <p className="muted">{run.name.detail}</p>}
        </div>
        {summary && !run.running && (
          <ActionMenu
            title="Checkup actions"
            items={[
              {
                label: "Check every computer again",
                detail: "Searches the whole car, so it takes a few minutes. Park first.",
                onSelect: () => void control.start(true),
              },
              {
                label: "Share result",
                detail: "A picture with no VIN, mileage or location.",
                onSelect: () => onView("share"),
              },
              {
                label: "See every computer",
                detail: "What each one answered, code by code.",
                onSelect: onFullScan,
              },
            ]}
          />
        )}
      </header>

      <ErrorBanner error={error} />
      {run.problem && !run.running && !summary && (
        <div className="card ck-start">
          <strong>{run.problem}</strong>
          <ol className="ck-todo">
            <li>Turn the key on, or press Start without the brake. The engine can stay off.</li>
            <li>Push the adapter all the way into the socket. Its light should be on.</li>
            <li>Try again. A car that has been asleep can take a few seconds to wake up.</li>
          </ol>
          {!phone && <button className="primary" onClick={action.run}>{action.label}</button>}
        </div>
      )}
      {run.problem && summary && (
        <div className="banner serious">
          <span className="b-code">ended early</span>
          <span>{run.problem} What was read before that is below.</span>
        </div>
      )}

      {run.running && (
        <div className="card ck-running">
          <strong>Checking your car</strong>
          <div
            className="ck-bar"
            role="progressbar"
            aria-label="Checkup progress"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(progress(run) * 100)}
          >
            <span style={{ width: `${Math.round(progress(run) * 100)}%` }} />
          </div>
          <Steps run={run} />
          {!phone && <button onClick={action.run}>{action.label}</button>}
        </div>
      )}

      {!run.running && !summary && !run.problem && (
        <div className="card ck-start">
          <strong>Ready to check this car</strong>
          <p className="muted">
            It reads every computer's faults and tells you what matters first. It only reads, and
            changes nothing on the car.
          </p>
          {!phone && <button className="primary" onClick={action.run}>{action.label}</button>}
        </div>
      )}

      {summary && !run.running && (
        <>
          <div className={`ck-answer ${summary.headline.tone}`} role="status">
            <Glyph name={MARK[summary.headline.tone]} size={26} />
            <div>
              <strong>{summary.headline.text}</strong>
              <small>{summary.headline.detail}</small>
            </div>
          </div>

          {top && (
            <div className="card ck-top">
              <h3>{top.title}</h3>
              <Tags issue={top} />
              <p>{top.advice.means}</p>
              {!phone && (
                <button
                  className={top.standing === "active" ? "primary" : undefined}
                  onClick={() => onView({ issue: top })}
                >
                  What to do
                </button>
              )}
              {phone && top.standing !== "active" && (
                <button onClick={() => onView({ issue: top })}>What to do</button>
              )}
            </div>
          )}

          {rest.length > 0 && (
            <div className="card ck-rest">
              <h3>Also found</h3>
              {rest.map((i) => (
                <IssueRow
                  key={`${i.module}-${i.code}`}
                  issue={i}
                  onOpen={() => onView({ issue: i })}
                />
              ))}
            </div>
          )}

          {summary.gone.length > 0 && (
            <div className="banner ok">
              <span className="b-code">gone</span>
              <span>
                {summary.gone.join(", ")}{" "}
                {summary.gone.length === 1 ? "was" : "were"} here last time and{" "}
                {summary.gone.length === 1 ? "is" : "are"} not any more.
              </span>
            </div>
          )}

          {!phone && !summary.complete && (
            <button
              className={top?.standing === "active" ? undefined : "primary"}
              onClick={() => void control.start(true)}
            >
              Check every computer
            </button>
          )}

          {run.extras.length > 0 && <Extras extras={run.extras} />}

          {recalls.length > 0 && (
            <button className={`card ck-row ck-recalls${parkIt ? " serious" : ""}`} onClick={() => onView("recalls")}>
              <Glyph name="alert" size={22} />
              <span className="ck-row-text">
                <strong>{recallLine(recalls)}</strong>
                <small>
                  {parkIt
                    ? "At least one says not to drive an affected car. Check yours now."
                    : "Repairs are free. See if yours still needs one."}
                </small>
              </span>
              <Glyph name="next" size={18} />
            </button>
          )}

          <Disclosure
            summary={easy ? "What was checked" : "Steps of this checkup"}
            className="ck-what"
          >
            <Steps run={run} />
          </Disclosure>
        </>
      )}

      {typeof view === "object" && view && (
        <IssueSheet issue={view.issue} shape={shapeFor(run.name?.body)} onClose={() => onView(null)} onAsk={onAsk} />
      )}
      {view === "recalls" && run.recalls && (
        <RecallSheet car={car} recalls={recalls} onClose={() => onView(null)} />
      )}
      {view === "share" && summary && (
        <ShareCheckup car={car} summary={summary} onClose={() => onView(null)} />
      )}
    </section>
  );
}

/* ------------------------------------------------------------------ */
/* sheets                                                              */
/* ------------------------------------------------------------------ */

function IssueSheet({
  issue,
  shape,
  onClose,
  onAsk,
}: {
  issue: CheckupIssue;
  shape: ReturnType<typeof shapeFor>;
  onClose: () => void;
  onAsk: (issue: CheckupIssue) => void;
}) {
  return (
    <Sheet
      open
      tall
      onClose={onClose}
      title="What to do"
      footer={
        <button className="primary" onClick={() => { onClose(); onAsk(issue); }}>
          <Glyph name="spark" size={18} /> Ask your mechanic
        </button>
      }
    >
      <div className="ck-sheet">
        <h3>{issue.title}</h3>
        <Tags issue={issue} />
        <p>{issue.advice.means}</p>
        <ol className="ck-todo">
          {issue.advice.steps.map((s) => <li key={s}>{s}</li>)}
        </ol>
        <p className="muted">
          Reported by: {issue.module_name}
          {issue.failure_type && <> · How it failed: {issue.failure_type}</>}
        </p>
        <WhereItIs placed={{ region: issue.region, part: issue.part }} what={issue.title} shape={shape} />
      </div>
    </Sheet>
  );
}

function RecallSheet({
  car,
  recalls,
  onClose,
}: {
  car: string;
  recalls: Recall[];
  onClose: () => void;
}) {
  return (
    <Sheet
      open
      tall
      onClose={onClose}
      title="Recalls"
      footer={
        <a className="button-link primary" href={NHTSA_CHECK} target="_blank" rel="noreferrer">
          Check my VIN with NHTSA
        </a>
      }
    >
      <div className="ck-sheet">
        <p>
          These cover some {car} vehicles, not always yours, and yours may already be repaired. NHTSA's
          own check takes your VIN and says for certain. A dealer does recall repairs for free.
        </p>
        {recalls.map((r) => (
          <div key={r.campaign} className={`card ck-recall${r.do_not_drive ? " serious" : ""}`}>
            {(r.do_not_drive || r.park_outside) && (
              <strong className="ck-urgent">
                {r.do_not_drive
                  ? "Do not drive an affected car until it is repaired"
                  : "Park an affected car outside, away from buildings"}
              </strong>
            )}
            <strong>{plainPart(r.component)}</strong>
            <p>{r.consequence || r.summary}</p>
            <Disclosure summary="The whole notice">
              <p>{r.summary}</p>
              <p>{r.remedy}</p>
            </Disclosure>
            <small className="faint">
              Campaign {r.campaign}{r.reported ? `, reported ${r.reported}` : ""}
            </small>
          </div>
        ))}
      </div>
    </Sheet>
  );
}

/** `EXTERIOR LIGHTING:HEADLIGHTS` as a person would say it. */
function plainPart(component: string): string {
  const last = component.split(":").filter(Boolean).pop() ?? component;
  const s = last.trim().toLowerCase();
  return s ? s[0].toUpperCase() + s.slice(1) : "Recall";
}
