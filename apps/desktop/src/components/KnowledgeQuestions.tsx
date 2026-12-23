// Facts that contradict each other, for the person to settle.
//
// Two devices, or two visits, can come away with "works" and "does nothing"
// about one thing. Rules settle what is plain and the AI most of the rest;
// what is left here is what only the person knows. Nothing is deleted whatever
// they pick, so each choice is one tap with no confirmation, and can be undone
// from the car's history.

import { useCallback, useEffect, useState } from "react";
import { api, describeError } from "../api/client";
import type { KnowledgeQuestion, KnowledgeQuestions } from "../api/types";
import { askingChanged } from "../hooks/useAsking";
import { factOrigin, subjectName } from "./factText";
import { ActionMenu } from "./phone";
import { ErrorBanner, Spinner } from "./primitives";

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function KnowledgeQuestionList({ onChanged }: { onChanged?: () => void }) {
  const [data, setData] = useState<KnowledgeQuestions | null>(null);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [asking, setAsking] = useState(false);
  const [said, setSaid] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setData(await api.knowledgeQuestions());
    } catch {
      // The garage is still worth showing without this.
      setData(null);
    }
  }, []);
  useEffect(() => { void load(); }, [load]);

  async function settle(q: KnowledgeQuestion, choice: "keep" | "both" | "leave", fact?: string) {
    setError(null);
    try {
      await api.decideKnowledge({ vin: q.vin, subject: q.subject.subject, choice, fact });
      await load();
      askingChanged();
      onChanged?.();
    } catch (e) {
      setError(describeError(e));
    }
  }

  async function sortOut() {
    setAsking(true);
    setSaid(null);
    setError(null);
    try {
      const r = await api.reconcileKnowledge();
      setSaid(
        r.problem ??
          [
            r.settled > 0 && `${r.settled} sorted out`,
            r.asking > 0 && `${r.asking} for you to decide`,
            r.open > 0 && `${r.open} left side by side`,
          ].filter(Boolean).join(", ") + ".",
      );
      await load();
      askingChanged();
      onChanged?.();
    } catch (e) {
      setError(describeError(e));
    } finally {
      setAsking(false);
    }
  }

  if (!data || (data.questions.length === 0 && data.open === 0 && !said && !error)) return null;

  return (
    <div className="fact-questions">
      <ErrorBanner error={error} />
      {data.questions.map((q) => (
        <div className="card fact-question" key={`${q.vin}-${q.subject.subject}`}>
          <div className="fact-question-head">
            <div>
              <strong>{subjectName(q.subject.subject)}: which is right?</strong>
              <div className="faint">{q.car ?? `VIN …${q.vin.slice(-8)}`}</div>
            </div>
            <ActionMenu
              title="Other answers"
              label="Other"
              items={[
                { label: "They are all true", detail: "Keep showing each of them.", onSelect: () => void settle(q, "both") },
                { label: "I don't know", detail: "Leave them side by side and stop asking.", onSelect: () => void settle(q, "leave") },
              ]}
            />
          </div>
          {q.subject.shown.map((f) => (
            <button key={f.id} className="fact-choice" onClick={() => void settle(q, "keep", f.id)}>
              <span className="fact-choice-claim">{f.claim}</span>
              <span className="faint">
                {factOrigin(f)}
                {q.suggests === f.id && <span className="tag fact-pick">AI's pick</span>}
              </span>
            </button>
          ))}
          {q.reason && <div className="explain">AI: {q.reason}</div>}
        </div>
      ))}
      {(data.open > 0 || said) && (
        <div className="row fact-open" style={{ gap: 8 }}>
          <span className="faint">
            {said ?? `${plural(data.open, "thing has", "things have")} more than one answer. Nothing is lost; they are shown side by side.`}
          </span>
          {data.open > 0 && (
            <button onClick={() => void sortOut()} disabled={asking}>
              {asking ? <Spinner label="Asking the AI" /> : "Sort out with AI"}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
