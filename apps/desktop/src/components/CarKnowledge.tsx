// Everything kept about one car: what is shown, what is behind it, and why.
//
// Nothing the app learned is ever thrown away, which is only worth something
// if it can be seen. This is where: the older facts, who set them aside and
// the reason given, and a way to take that back.

import { useCallback, useEffect, useState } from "react";
import { api, describeError } from "../api/client";
import type { KnownSubject } from "../api/types";
import { askingChanged } from "../hooks/useAsking";
import { OUTCOME, decidedBy, factOrigin, subjectName } from "./factText";
import { Disclosure } from "./phone";
import { ErrorBanner, Spinner } from "./primitives";

const STANDING: Partial<Record<KnownSubject["standing"], string>> = {
  open: "not sorted out",
  asking: "for you to decide",
  unsure: "undecided",
};

export function CarKnowledge({ vin, onChanged }: { vin?: string; onChanged?: () => void }) {
  const [data, setData] = useState<{ vin: string; subjects: KnownSubject[] } | null>(null);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);

  const load = useCallback(async () => {
    try {
      setData(await api.carLedger(vin));
      setError(null);
    } catch (e) {
      setError(describeError(e));
    }
  }, [vin]);
  useEffect(() => { void load(); }, [load]);

  async function act(work: () => Promise<unknown>) {
    setError(null);
    try {
      await work();
      await load();
      askingChanged();
      onChanged?.();
    } catch (e) {
      setError(describeError(e));
    }
  }

  if (!data) return error ? <ErrorBanner error={error} /> : <Spinner label="Reading what is known" />;

  const visible = data.subjects.filter((s) => s.shown.length > 0);
  const hidden = data.subjects.flatMap((s) => s.hidden.map((f) => ({ ...f, about: s.subject })));

  return (
    <div className="car-knowledge">
      <ErrorBanner error={error} />
      {visible.length === 0 && <p className="muted">Nothing is known about this car yet.</p>}
      {visible.map((s) => (
        <section className="fact-subject" key={s.subject}>
          <h3>
            {subjectName(s.subject)}
            {STANDING[s.standing] && <span className="tag pending">{STANDING[s.standing]}</span>}
          </h3>
          {s.shown.map((f) => (
            <div className="fact" key={f.id}>
              <div className="fact-text">
                <div className="knowledge-claim">
                  {f.claim}
                  {f.condition && <span className="faint"> When: {f.condition}.</span>}
                </div>
                <div className="knowledge-evidence">
                  {f.outcome !== "observed" && `${OUTCOME[f.outcome] ?? f.outcome} · `}
                  {factOrigin(f)}
                </div>
                <div className="knowledge-evidence">{f.evidence}</div>
              </div>
              {/* One tap, because it is undone below as easily. */}
              <button
                aria-label={`Remove from view: ${f.claim}`}
                onClick={() => void act(() => api.decideKnowledge({ vin: data.vin, subject: s.subject, choice: "hide", fact: f.id }))}
              >
                Remove
              </button>
            </div>
          ))}
          {s.earlier.length > 0 && (
            <Disclosure summary={`Also kept (${s.earlier.length})`}>
              {s.earlier.map((f) => (
                <div className="fact" key={f.id}>
                  <div className="fact-text">
                    <div className="knowledge-claim">{f.claim}</div>
                    <div className="knowledge-evidence">{factOrigin(f)}</div>
                    <div className="knowledge-evidence">
                      {f.why}
                      {f.decision && s.decision?.id === f.decision && ` (${decidedBy(s.decision.decided_by)})`}
                    </div>
                  </div>
                  {f.decision ? (
                    <button onClick={() => void act(() => api.undoKnowledge(f.decision!))}>Undo</button>
                  ) : (
                    <button
                      onClick={() => void act(() => api.decideKnowledge({ vin: data.vin, subject: s.subject, choice: "keep", fact: f.id }))}
                    >
                      Show this one
                    </button>
                  )}
                </div>
              ))}
            </Disclosure>
          )}
        </section>
      ))}
      {hidden.length > 0 && (
        <Disclosure summary={`Removed from view (${hidden.length})`}>
          {hidden.map((f) => (
            <div className="fact" key={f.id}>
              <div className="fact-text">
                <div className="knowledge-claim">{f.claim}</div>
                <div className="knowledge-evidence">{subjectName(f.about)} · {factOrigin(f)}</div>
              </div>
              {f.decision && <button onClick={() => void act(() => api.undoKnowledge(f.decision!))}>Bring back</button>}
            </div>
          ))}
        </Disclosure>
      )}
    </div>
  );
}
