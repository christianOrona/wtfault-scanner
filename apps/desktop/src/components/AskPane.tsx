import { Glyph } from "./Instruments";
// Ask the agent anything, and let it read the vehicle to answer.
//
// Only prose is sent back to the server. The tool traffic from previous turns
// is deliberately not replayed from here: the client is not the authority on
// what the truck said, and letting it post tool results would be a way to put
// words in the diagnostic core's mouth.

import { useEffect, useRef, useState } from "react";
import { api, describeError } from "../api/client";
import type { AgentQuestion, AgentStatus, CouncilReport, ProposedChange, TraceEntry } from "../api/types";
import { ChangeFlow } from "./ChangeFlow";
import { ErrorBanner, Spinner } from "./primitives";
import { PaneIntro } from "../explain";
import { TraceList } from "./InspectPane";
import { ActionMenu, Disclosure, Hint } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";

interface Turn {
  role: "user" | "assistant";
  content: string;
  trace?: TraceEntry[];
  /** A question the agent put to the person, with answers to choose between. */
  question?: AgentQuestion | null;
  /** Which option they picked, once they have. Keeps the buttons on screen as
   *  a record of what was asked rather than vanishing the question. */
  answered?: string;
  /** A change the assistant previewed, offered to the person to make. */
  proposal?: ProposedChange | null;
  /** What each council member said, when the council answered. */
  council?: CouncilReport | null;
}

/**
 * Render `**bold**` and `` `code` `` and leave everything else alone.
 *
 * Models write markdown whether or not you ask them to, and showing the raw
 * asterisks looks broken. This handles the two markers that actually appear in
 * practice rather than pulling in a markdown library and its sanitiser — the
 * text is inserted as React children, never as HTML, so there is no injection
 * surface to defend.
 */
function renderInline(text: string): React.ReactNode[] {
  const parts: React.ReactNode[] = [];
  const pattern = /\*\*(.+?)\*\*|`([^`]+)`/g;
  let last = 0;
  let m: RegExpExecArray | null;
  let key = 0;

  while ((m = pattern.exec(text)) !== null) {
    if (m.index > last) parts.push(text.slice(last, m.index));
    if (m[1] !== undefined) parts.push(<strong key={key++}>{m[1]}</strong>);
    else parts.push(<code key={key++}>{m[2]}</code>);
    last = m.index + m[0].length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return parts;
}

const SUGGESTIONS = [
  "What is wrong with this vehicle?",
  "Is it safe to drive home?",
  "Explain the codes like I know nothing about cars",
  "What would it cost to fix?",
];

export function AskPane({
  agent,
  connected,
  onEvidence,
  onOpenSettings,
  onFinished,
  seed,
}: {
  agent: AgentStatus | null;
  connected: boolean;
  onEvidence: (ref: number) => void;
  onOpenSettings: () => void;
  /** A chat turn can scan the vehicle too, so the sidebar may be stale. */
  onFinished?: () => void;
  /** A conversation to start, from "Ask your mechanic" on the Codes screen.
   *  Sent once per id, as a new chat: it is about those codes, and what was
   *  said before about something else would only muddy the answer. */
  seed?: { id: number; text: string } | null;
}) {
  const [turns, setTurns] = useState<Turn[]>([]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const boxRef = useRef<HTMLTextAreaElement>(null);
  const phone = useIsPhone();

  // Scroll the conversation itself to its end. `scrollIntoView` scrolls every
  // scrollable ancestor too, and on a phone that dragged the whole app shell -
  // app bar and all - up under the status bar.
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    if (typeof el.scrollTo === "function") el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
    else el.scrollTop = el.scrollHeight;
  }, [turns.length, busy]);

  // The phone's box grows with what is typed, up to a few lines, and then
  // scrolls inside itself.
  useEffect(() => {
    const el = boxRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 140)}px`;
  }, [input, phone]);

  // Start the seeded conversation once the pane is free. If a reply is still
  // being written, it waits for that rather than being dropped.
  const seeded = useRef<number | null>(null);
  useEffect(() => {
    if (!seed || seed.id === seeded.current || busy || !agent?.ready) return;
    seeded.current = seed.id;
    void send(seed.text, undefined, true);
    // `send` is recreated every render; the seed id is what decides.
  }, [seed?.id, busy, agent?.ready]);

  async function send(text: string, answering?: number, fresh = false) {
    const question = text.trim();
    if (!question || busy) return;

    // Mark the turn whose question this answers, so the buttons stay on screen
    // showing what was asked and what was chosen. Removing them would leave the
    // person's bare answer above with nothing saying what it answered.
    const history = (fresh ? [] : turns).map((t, i) =>
      i === answering ? { ...t, answered: question } : t,
    );

    const next: Turn[] = [...history, { role: "user", content: question }];
    setTurns(next);
    setInput("");
    setBusy(true);
    setError(null);

    try {
      const res = await api.ask(next.map((t) => ({ role: t.role, content: t.content })));
      setTurns([
        ...next,
        {
          role: "assistant",
          content: res.text || "(the model returned nothing)",
          trace: res.trace,
          question: res.question,
          proposal: res.proposed_change ?? null,
          council: res.council ?? null,
        },
      ]);
      onFinished?.();
    } catch (e) {
      setError(describeError(e));
      // Keep the question on screen: retyping it after a provider hiccup is
      // pure friction.
      setTurns(next);
    } finally {
      setBusy(false);
    }
  }

  if (!agent?.ready) {
    return (
      <div className="pane">
        <div className="card">
          {!phone&&<div className="desk-icon purple"><Glyph name="spark"/></div>}
          <strong>AI is not set up yet.</strong>
          <p className="muted">Your mechanic is an AI model you choose. There is a free one, and it takes a minute to add.</p>
          <button className="primary" onClick={onOpenSettings}>Set one up</button>
          {/* Said, so "Ask your mechanic" does not look like it did nothing. */}
          {seed && seeded.current !== seed.id && (
            <p className="faint" style={{ marginTop: 10 }}>
              Your question about these codes is waiting and will be sent as soon as AI is set up.
            </p>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className={`pane${phone ? " ask-pane" : ""}`} style={{ display: "flex", flexDirection: "column", padding: 0 }}>
      {phone && (turns.length > 0 || !!agent.council?.length) && (
        <div className="ask-toolbar">
          {agent.council?.length ? (
            <span className="faint ask-council">
              Mechanic council
              <Hint label="Who is answering">
                {agent.provider?.label}, {agent.council.map((m) => m.label).join(", ")}
              </Hint>
            </span>
          ) : <span />}
          {turns.length > 0 && (
            <ActionMenu
              items={[
                {
                  label: "New conversation",
                  detail: "Clear this conversation and start again. Nothing on the vehicle changes.",
                  onSelect: () => { setTurns([]); setError(null); },
                  disabled: busy,
                },
              ]}
            />
          )}
        </div>
      )}
      <div ref={listRef} className="ask-list" style={{ flex: 1, overflowY: "auto", padding: 16, minHeight: 0 }}>
        <PaneIntro kind="concept" id="ask" />
        {!turns.length && phone && (
          <div className="ask-empty">
            <strong>Ask about this vehicle</strong>
            <p className="muted">
              It reads whatever it needs to answer, and says so when it is going on general
              knowledge instead of a measurement.
            </p>
          </div>
        )}
        {!turns.length && !phone && (
          <div className="card">
            <strong>Ask about this vehicle</strong>
            <p className="muted">
              The agent will read whatever it needs to answer. It only reports what it actually
              measured, and says so when it is going on general knowledge instead.
            </p>
            <div className="row">
              {SUGGESTIONS.map((s) => (
                <button key={s} onClick={() => void send(s)} disabled={!connected}><Glyph name="spark" size={19}/>{s}</button>
              ))}
            </div>
            {!connected && (
              <div className="faint" style={{ marginTop: 8 }}>
                Connect to a vehicle first.
              </div>
            )}
          </div>
        )}

        {turns.map((t, i) => phone && t.role === "user" ? (
          // A question is a bubble on the right, the way every messaging app
          // draws the person's own side.
          <div key={i} className="ask-bubble-user">{renderInline(t.content)}</div>
        ) : (
          <div key={i} className={`card${phone ? " ask-card" : ""}`} style={phone ? undefined : {
            borderLeft: t.role === "user" ? "3px solid var(--accent)" : "3px solid var(--line)",
          }}>
            <div className="faint ask-who" style={phone ? undefined : { fontSize: 11, textTransform: "uppercase", letterSpacing: "0.06em", marginBottom: 4 }}>
              {t.role === "user" ? "you" : "ai mechanic"}
            </div>
            <div style={{ whiteSpace: "pre-wrap" }}>{renderInline(t.content)}</div>
            {/* The change itself, where the request for it was answered. The
                assistant chose which setting and which way; everything on the
                card — bytes, checks, the button — comes from the core, read
                from the vehicle as it is drawn, and nothing happens until the
                person types the confirmation. */}
            {t.proposal && (
              <div className="proposed-change">
                <ChangeFlow
                  featureId={t.proposal.feature_id}
                  desired={t.proposal.desired}
                  autoPreview
                  onChanged={onFinished}
                />
              </div>
            )}
            {t.question && (
              <AskedBack
                question={t.question}
                answered={t.answered}
                disabled={busy}
                onAnswer={(choice) => void send(choice, i)}
              />
            )}
            {t.council && <CouncilOpinions council={t.council} phone={phone} />}
            {/* On a phone, one disclosure rather than one inside another: the
                trace list already folds itself away behind its own count. */}
            {!!t.trace?.length && phone && (
              <div className="ask-trace"><TraceList trace={t.trace} onEvidence={onEvidence} /></div>
            )}
            {!!t.trace?.length && !phone && (
              <details style={{ marginTop: 8 }}>
                <summary className="faint" style={{ cursor: "pointer", fontSize: 12 }}>
                  what it read to answer this ({t.trace.filter((e) => e.type === "tool").length} reads)
                </summary>
                <TraceList trace={t.trace} onEvidence={onEvidence} />
              </details>
            )}
          </div>
        ))}

        {busy && (
          <div className={`card${phone ? " ask-card" : ""}`}>
            <Spinner
              label={agent.council?.length ? "Reading the vehicle and asking the council" : "Reading the vehicle and thinking"}
            />
          </div>
        )}

        {/* Under the conversation rather than beside the box: these are things
            to ask next, and they belong where the last answer ended. */}
        {!busy && !phone && <Suggestions turns={turns} connected={connected} busy={busy} onPick={send} />}

        <ErrorBanner error={error} />
      </div>

      {phone && (
        <PhoneComposer
          turns={turns}
          connected={connected}
          busy={busy}
          input={input}
          boxRef={boxRef}
          onInput={setInput}
          onSend={() => void send(input)}
        />
      )}

      {!phone && (
      <div style={{ borderTop: "1px solid var(--line)", padding: 12, flex: "0 0 auto" }}>
        <div className="row">
          <input
            type="text"
            style={{ flex: 1 }}
            value={input}
            placeholder={connected ? "Ask anything about this vehicle…" : "Connect to a vehicle first"}
            disabled={busy || !connected}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void send(input);
              }
            }}
          />
          <button
            className="primary"
            onClick={() => void send(input)}
            disabled={busy || !connected || !input.trim()}
          >
            Ask
          </button>
          {turns.length > 0 && (
            <button onClick={() => { setTurns([]); setError(null); }} disabled={busy}>
              Clear
            </button>
          )}
        </div>
        {!!agent.council?.length && (
          <div className="faint" style={{ marginTop: 6, fontSize: 12 }}>
            Mechanic council: {agent.provider?.label}, {agent.council.map((m) => m.label).join(", ")}
          </div>
        )}
      </div>
      )}
    </div>
  );
}

/**
 * The phone's composer: pinned under the conversation, above the bottom
 * navigation, with the follow-ups as a row of chips just above it.
 *
 * A chip puts its whole question in the box rather than sending it. The
 * desktop shows the full prompt in a tooltip; a finger cannot hover, so the
 * question is shown where it can be read - and changed - before it goes.
 */
function PhoneComposer({
  turns,
  connected,
  busy,
  input,
  boxRef,
  onInput,
  onSend,
}: {
  turns: Turn[];
  connected: boolean;
  busy: boolean;
  input: string;
  boxRef: React.RefObject<HTMLTextAreaElement>;
  onInput: (text: string) => void;
  onSend: () => void;
}) {
  const chips: Suggestion[] = !connected || busy
    ? []
    : turns.length
      ? suggest(turns, connected)
      : SUGGESTIONS.map((q) => ({ label: q, prompt: q }));
  return (
    <div className="ask-composer">
      {chips.length > 0 && (
        <div className="ask-chips" role="list" aria-label="Suggested questions">
          {chips.map((c) => (
            <button
              key={c.label}
              role="listitem"
              className="ask-chip"
              onClick={() => {
                onInput(c.prompt);
                boxRef.current?.focus();
              }}
            >
              {c.label}
            </button>
          ))}
        </div>
      )}
      <div className="ask-compose-row">
        <textarea
          ref={boxRef}
          rows={1}
          className="ask-box"
          value={input}
          enterKeyHint="send"
          placeholder={connected ? "Ask about this vehicle…" : "Connect to a vehicle first"}
          aria-label="Your question"
          disabled={busy || !connected}
          onChange={(e) => onInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              onSend();
            }
          }}
        />
        <button
          className="primary ask-send"
          aria-label="Send"
          onClick={onSend}
          disabled={busy || !connected || !input.trim()}
        >
          {busy ? <span className="spin" /> : <span aria-hidden="true">↑</span>}
        </button>
      </div>
    </div>
  );
}

/**
 * The assistant asking the person something, with the answers to pick from.
 *
 * This is the half of the conversation that was missing. The agent could read
 * the vehicle and it could talk; what it could not do was find out something
 * only the person knows — what the dash menu shows, whether the noise is there
 * cold — without writing the question into a paragraph and hoping for a typed
 * reply in a shape it could use. A question buried in prose gets skipped, and
 * then it is guessing about the one thing it could have asked.
 *
 * A button sends the option as an ordinary message, through the same path as
 * anything typed. It is a shortcut to typing, never an action taken on
 * somebody's behalf, and there is deliberately nothing here that could become
 * one: the options are text and the only thing that happens to them is being
 * sent as a message.
 *
 * The buttons stay after an answer, showing which was chosen. Removing them
 * would leave a bare "Off" in the transcript with nothing saying what it
 * answered.
 */
function AskedBack({
  question,
  answered,
  disabled,
  onAnswer,
}: {
  question: AgentQuestion;
  answered?: string;
  disabled: boolean;
  onAnswer: (choice: string) => void;
}) {
  return (
    <div className="asked-back">
      <div className="asked-back-q">{question.question}</div>
      {question.why && <div className="asked-back-why">{question.why}</div>}
      <div className="row" style={{ gap: 6, marginTop: 8, flexWrap: "wrap" }}>
        {question.options.map((o) => (
          <button
            key={o}
            className={`mini${answered === o ? " primary" : ""}`}
            disabled={disabled || !!answered}
            onClick={() => onAnswer(o)}
          >
            {o}
          </button>
        ))}
      </div>
      {/* Never a closed list. The options are the assistant's guess at the
          answers, and a person whose answer is not among them needs somewhere
          to put it — the box below has always been that somewhere, and saying
          so is cheaper than a sixth button reading "something else". */}
      {!answered && (
        <div className="faint asked-back-hint">
          Or just type an answer — these are only shortcuts.
        </div>
      )}
    </div>
  );
}

/** One thing worth asking next, and the question that asks it. */
interface Suggestion {
  label: string;
  prompt: string;
}

/**
 * Follow-ups that have not been done yet in this conversation.
 *
 * Deliberately derived from the **trace** — which tools actually ran — rather
 * than from the reply text. Reading the model's prose to guess what it meant
 * would make these buttons a second, worse interpretation of an answer that is
 * already on screen, and they would be wrong exactly when the answer was
 * surprising.
 *
 * What they are instead is a statement of fact: this has not been read yet, and
 * here is the question that reads it. Nothing here can do anything the person
 * could not already do from the tabs — each button sends an ordinary question
 * through the ordinary path, so every gate, confirmation and refusal along the
 * way still applies. A button is a shortcut, never a privilege.
 */
function suggest(turns: Turn[], connected: boolean): Suggestion[] {
  if (!connected) return [];

  const ran = new Set<string>();
  for (const t of turns) {
    for (const e of t.trace ?? []) {
      if (e.type === "tool") ran.add(e.name);
    }
  }

  const all: (Suggestion & { done: boolean })[] = [
    {
      label: "What vehicle is this?",
      prompt: "Identify this vehicle and tell me what you can read from the VIN.",
      done: ran.has("identify_vehicle"),
    },
    {
      label: "Any stored codes?",
      prompt: "Read the stored trouble codes and explain what each one means in plain English.",
      done: ran.has("read_dtcs"),
    },
    {
      label: "What's wearing out?",
      prompt:
        "Read the on-board self-test results and tell me which parts are passing but close to " +
        "their limits, before they set a code.",
      done: ran.has("read_monitor_tests"),
    },
    {
      label: "Ready for an emissions test?",
      prompt: "Check the emissions readiness monitors and tell me whether this would pass a test.",
      done: ran.has("read_readiness"),
    },
    {
      label: "Everything on the bus",
      prompt:
        "Scan every module on the vehicle, including the ones the emissions services do not " +
        "reach, and tell me what you found.",
      done: ran.has("scan_all_modules"),
    },
  ];

  // Only what has not been done. Offering to re-read something just read is
  // noise, and on a long conversation it would be most of the row.
  return all.filter((s) => !s.done).map(({ label, prompt }) => ({ label, prompt }));
}

/** The follow-up row. Hidden entirely when there is nothing useful left. */
function Suggestions({
  turns,
  connected,
  busy,
  onPick,
}: {
  turns: Turn[];
  connected: boolean;
  busy: boolean;
  onPick: (prompt: string) => void;
}) {
  const items = suggest(turns, connected);
  if (!items.length) return null;

  return (
    <div className="suggestions">
      <span className="faint">Or ask:</span>
      {items.map((s) => (
        <button
          key={s.label}
          className="mini"
          disabled={busy}
          title={s.prompt}
          onClick={() => onPick(s.prompt)}
        >
          {s.label}
        </button>
      ))}
    </div>
  );
}

/**
 * Each council member's opinion, folded away under the answer it fed. The
 * answer above is already the merged one; this is for anyone who wants to see
 * where the mechanics agreed or did not.
 */
function CouncilOpinions({ council, phone = false }: { council: CouncilReport; phone?: boolean }) {
  if (!council.opinions.length) return null;
  const answered = council.opinions.filter((o) => o.text).length;
  const summary = (
    <>
      What each mechanic said ({answered} of {council.opinions.length} answered
      {council.merged ? "" : ", answer is " + council.lead + "'s alone"})
    </>
  );
  const opinions = council.opinions.map((o, i) => (
    <div key={i} style={{ marginTop: i ? 8 : 0 }}>
      <strong style={{ fontSize: phone ? 13 : 12 }}>{o.member}</strong>
      {o.text ? (
        <div style={{ whiteSpace: "pre-wrap" }}>{renderInline(o.text)}</div>
      ) : (
        <div className="faint">No opinion: {o.error ?? "it did not answer"}</div>
      )}
    </div>
  ));
  if (phone) return <Disclosure summary={summary}>{opinions}</Disclosure>;
  return (
    <details style={{ marginTop: 8 }}>
      <summary className="faint" style={{ cursor: "pointer", fontSize: 12 }}>
        {summary}
      </summary>
      {council.opinions.map((o, i) => (
        <div key={i} style={{ marginTop: 8 }}>
          <strong style={{ fontSize: 12 }}>{o.member}</strong>
          {o.text ? (
            <div style={{ whiteSpace: "pre-wrap" }}>{renderInline(o.text)}</div>
          ) : (
            <div className="faint">No opinion: {o.error ?? "it did not answer"}</div>
          )}
        </div>
      ))}
    </details>
  );
}
