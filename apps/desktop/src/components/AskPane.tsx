import { Glyph } from "./Instruments";
// Ask the agent anything, and let it read the vehicle to answer.
//
// Only prose and the person's own pictures are sent back to the server. The
// tool traffic from previous turns is deliberately not replayed from here: the
// client is not the authority on what the truck said, and letting it post tool
// results would be a way to put words in the diagnostic core's mouth.

import { useCallback, useEffect, useRef, useState } from "react";
import { api, describeError } from "../api/client";
import type { AgentQuestion, AgentStatus, ChatInList, CouncilReport, ProposedChange, TraceEntry } from "../api/types";
import { ChangeFlow } from "./ChangeFlow";
import { ErrorBanner, Spinner } from "./primitives";
import { PaneIntro } from "../explain";
import { TraceList } from "./InspectPane";
import { ActionMenu, Disclosure, Hint, Sheet } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";
import { dateTime } from "./CompareSessions";
import { MAX_PICTURES, picturesOf, toWire, type Attachment } from "../media/pictures";
import { AttachButton, AttachmentTray, noticed, SentPictures } from "./AskPictures";
import { PastChats } from "./PastChats";
import { AboutBar, excerpt, MessageActions } from "./AskActions";

interface Turn {
  /** What it is kept as. */
  id: string;
  role: "user" | "assistant";
  content: string;
  /** Photos or a video sent with it. Kept in this conversation only. */
  attachments?: Attachment[];
  /** What was sent with it, when it comes from Past chats: "2 photos". The
   *  pictures themselves are not kept. */
  hadSent?: string;
  /** The part of an earlier answer this is about, when it was a reply. */
  replyTo?: string;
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

/** What the box is about, when it is not simply the next question. */
export type About =
  | { kind: "reply"; quote: string }
  | {
      kind: "edit";
      index: number;
      replyTo?: string;
      /** What was in the box before, for leaving the edit. */
      draft: { text: string; attachments: Attachment[] };
    };

/** An earlier question to ask again, at `index`. */
interface Again {
  index: number;
  replyTo?: string;
  /** As it was, with its own pictures. Otherwise with what is in the box. */
  repeat?: boolean;
  attachments?: Attachment[];
}

/** An id nothing else has, for a chat or a turn. */
function newId(kind: "chat" | "turn"): string {
  const random = crypto.getRandomValues(new Uint8Array(12));
  return `${kind}_${Array.from(random, (b) => b.toString(16).padStart(2, "0")).join("")}`;
}

/** Why a kept chat can only be read, or null when it can go on. */
function whyNot(c: ChatInList): string | null {
  if (c.can_continue) return null;
  const about = `This chat is about ${c.car ? `your ${c.car}` : "another car"}`;
  return c.car_unknown
    ? `${about}, and the car that is connected has not been identified. You can read it here.`
    : `${about}, and a different car is connected. You can read it here.`;
}

/** "a photo", "3 photos", "a video". */
function sentWith(photos: number, videos: number): string | undefined {
  const some = (n: number, one: string) => (n === 0 ? null : n === 1 ? `a ${one}` : `${n} ${one}s`);
  return [some(photos, "photo"), some(videos, "video")].filter(Boolean).join(" and ") || undefined;
}

/** What is asked when a picture is sent with no words. */
const JUST_LOOK = { photo: "What do you see in this photo?", video: "What do you see in this video?" };

/**
 * The conversation as the core takes it, with only the pictures it would pass
 * on: the newest, a message's together. Older ones would be sent to be thrown
 * away, and on a long conversation that is most of what is sent.
 */
function toMessages(turns: Turn[]) {
  let left = MAX_PICTURES;
  const out = [...turns].reverse().map((t) => {
    const n = (t.attachments ?? []).flatMap(picturesOf).length;
    const fits = n > 0 && n <= left;
    left = n > left ? 0 : left - n;
    return {
      role: t.role,
      content: t.replyTo
        ? `About this part of your earlier answer:\n"${t.replyTo}"\n\n${t.content}`
        : t.hadSent
          // Or it is asked about something it was never shown.
          ? `${t.content}\n\n(${t.hadSent} came with this message and cannot be shown any more.)`
          : t.content,
      ...(fits ? { attachments: t.attachments!.map(toWire) } : {}),
    };
  });
  return out.reverse();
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

/**
 * The conversation itself, held by the app rather than by the pane.
 *
 * The pane is drawn in one place with a car and in another without, so its own
 * state would be lost by connecting, which is what somebody who has just shown
 * it a leak does next. It ends when the car is disconnected: the next one may
 * be a different car.
 */
export function useConversation(connected: boolean) {
  const [turns, setTurns] = useState<Turn[]>([]);
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  /** The conversation as it was before messages were taken out of it by asking
   *  an earlier question again, so that can be undone. */
  const [before, setBefore] = useState<Turn[] | null>(null);
  /** Stops the answer being written. */
  const stopper = useRef<AbortController | null>(null);
  /** What this conversation is kept as, once something was asked in it. */
  const [chatId, setChatId] = useState<string | null>(null);
  /** Why it cannot go on: it is about a car that is not known to be this one. */
  const [otherCar, setOtherCar] = useState<string | null>(null);
  /** The seed already sent, so drawing the pane again does not resend it. */
  const seeded = useRef<number | null>(null);
  /** Goes up when a conversation ends, so a late answer to it is dropped. */
  const ended = useRef(0);
  const clear = useCallback(() => {
    ended.current += 1;
    stopper.current?.abort();
    setBefore(null);
    setChatId(null);
    setOtherCar(null);
    setTurns([]);
    setAttachments([]);
    setBusy(false);
    setError(null);
  }, []);
  const was = useRef(connected);
  useEffect(() => {
    if (was.current && !connected) clear();
    was.current = connected;
  }, [connected, clear]);
  return {
    turns, setTurns, attachments, setAttachments, busy, setBusy, error, setError,
    before, setBefore, chatId, setChatId, otherCar, setOtherCar, stopper, seeded, ended, clear,
  };
}

export function AskPane({
  agent,
  connected,
  conversation,
  onEvidence,
  onOpenSettings,
  onFinished,
  car = null,
  seed,
}: {
  agent: AgentStatus | null;
  connected: boolean;
  conversation: ReturnType<typeof useConversation>;
  onEvidence: (ref: number) => void;
  onOpenSettings: () => void;
  /** A chat turn can scan the vehicle too, so the sidebar may be stale. */
  onFinished?: () => void;
  /** The connected car's VIN, once it is known. */
  car?: string | null;
  /** A conversation to start, from "Ask your mechanic" on the Codes screen.
   *  Sent once per id, as a new chat: it is about those codes, and what was
   *  said before about something else would only muddy the answer. */
  seed?: { id: number; text: string } | null;
}) {
  const { turns, setTurns, attachments, setAttachments, busy, setBusy, error, setError, before, setBefore, chatId, setChatId, otherCar, setOtherCar, stopper, seeded, ended } = conversation;
  /** The kept chats, and whether their list is open. */
  const [past, setPast] = useState<ChatInList[]>([]);
  const [listing, setListing] = useState(false);
  const [input, setInput] = useState("");
  /** The answer being replied to, or the question being changed. */
  const [about, setAbout] = useState<About | null>(null);
  const [attachProblem, setAttachProblem] = useState<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const boxRef = useRef<HTMLTextAreaElement>(null);
  const phone = useIsPhone();

  // The list changes when something was answered, and what can be said about it
  // ("this car") when a car comes or goes.
  const refreshPast = useCallback(async () => {
    try {
      const { chats } = await api.chats();
      setPast(chats);
      return chats;
    } catch {
      // The pane works without it, and the list says so itself when opened.
      return null;
    }
  }, []);
  useEffect(() => {
    if (busy) return;
    void refreshPast().then((chats) => {
      const open = chats?.find((c) => c.id === chatId);
      if (open) setOtherCar(whyNot(open));
    });
  }, [busy, chatId, connected, car, listing, refreshPast, setOtherCar]);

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
  useEffect(() => {
    if (!seed || seed.id === seeded.current || busy || !agent?.ready) return;
    seeded.current = seed.id;
    void send(seed.text, undefined, true);
    // `send` is recreated every render; the seed id is what decides.
  }, [seed?.id, busy, agent?.ready]);

  /**
   * Ask. `from` asks an earlier question again: it and everything after it are
   * replaced, which is also what keeps the model from reading a wrong turn in
   * the conversation over and over.
   */
  async function send(text: string, answering?: number, fresh = false, from?: Again) {
    // Only what the person typed or left blank takes the pictures with it. A
    // question from the Codes screen, or an answer picked from a button, is
    // about something else, and they are still there afterwards.
    const typed = !fresh && answering === undefined && !from?.repeat;
    const sending = from?.repeat ? from.attachments ?? [] : typed ? attachments : [];
    const question = text.trim() || (sending.length ? JUST_LOOK[sending[0].kind] : "");
    if (!question || busy) return;

    // Mark the turn whose question this answers, so the buttons stay on screen
    // showing what was asked and what was chosen. Removing them would leave the
    // person's bare answer above with nothing saying what it answered.
    const kept = fresh ? [] : from ? turns.slice(0, from.index) : turns;
    const history = kept.map((t, i) =>
      i === answering || (from && i === from.index - 1 && t.answered) ? { ...t, answered: question } : t,
    );
    const replyTo = from ? from.replyTo : typed && about?.kind === "reply" ? about.quote : undefined;

    const chat = (!fresh && chatId) || newId("chat");
    setChatId(chat);
    if (fresh) setOtherCar(null);
    const [questionId, answerId] = [newId("turn"), newId("turn")];
    const next: Turn[] = [
      ...history,
      { id: questionId, role: "user", content: question, ...(replyTo ? { replyTo } : {}), ...(sending.length ? { attachments: sending } : {}) },
    ];
    // Its own answer is what asking again replaces. Anything later is more than
    // was asked for, so it can be brought back.
    setBefore(from && turns.length > from.index + 2 ? turns : null);
    setTurns(next);
    if (fresh && about) leaveAbout();
    if (typed) {
      setInput("");
      setAbout(null);
    }
    if (sending.length) {
      noticed(agent);
      if (typed) setAttachments([]);
    }
    setAttachProblem(null);
    setBusy(true);
    setError(null);

    const mine = ended.current;
    const stop = new AbortController();
    stopper.current = stop;
    try {
      const res = await api.ask(toMessages(next), {
        chat_id: chat,
        question_id: questionId,
        answer_id: answerId,
        text: question,
        reply_to: replyTo,
        replaces: from ? turns.slice(from.index).map((t) => t.id) : [],
      }, stop.signal);
      if (ended.current !== mine) return;
      setTurns([
        ...next,
        {
          id: answerId,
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
      if (ended.current !== mine) return;
      if (!stop.signal.aborted) setError(describeError(e));
      // Keep the question on screen: retyping it after a provider hiccup is
      // pure friction.
      setTurns(next);
    } finally {
      if (ended.current === mine) setBusy(false);
    }
  }

  const askAgain = (i: number) => {
    const t = turns[i];
    if (t.hadSent) {
      // Without what it was about, the same question gets a guess.
      edit(i);
      setAttachProblem(`Add ${t.hadSent} again first. Photos and videos are not kept with a chat.`);
      return;
    }
    void send(t.content, undefined, false, { index: i, repeat: true, replyTo: t.replyTo, attachments: t.attachments });
  };
  const reply = (i: number) => {
    leaveAbout();
    setAbout({ kind: "reply", quote: excerpt(turns[i].content) });
    boxRef.current?.focus();
  };
  const edit = (i: number) => {
    const draft = about?.kind === "edit" ? about.draft : { text: input, attachments };
    setAbout({ kind: "edit", index: i, replyTo: turns[i].replyTo, draft });
    setInput(turns[i].content);
    setAttachments(turns[i].attachments ?? []);
    setAttachProblem(null);
    boxRef.current?.focus();
  };
  /** Bring back what asking again took out, here and in the kept chat. */
  const undo = () => {
    if (!before) return;
    const ids = (all: Turn[]) => all.map((t) => t.id);
    const [show, hide] = [ids(before), ids(turns)];
    if (chatId) {
      void api.showTurns(chatId, show.filter((id) => !hide.includes(id)), hide.filter((id) => !show.includes(id)))
        .then(refreshPast)
        .catch((e) => setError(describeError(e)));
    }
    setTurns(before);
    setBefore(null);
    setError(null);
  };
  const openChat = async (id: string) => {
    const kept = await api.chat(id);
    clear();
    setChatId(id);
    setOtherCar(whyNot(kept));
    setTurns(kept.turns.map((t) => ({
      id: t.id,
      role: t.role,
      content: t.content,
      ...(t.reply_to ? { replyTo: t.reply_to } : {}),
      hadSent: sentWith(t.photos, t.videos),
    })));
    setListing(false);
  };
  const deleteChat = async (id: string) => {
    await api.deleteChat(id);
    if (id === chatId) clear();
    await refreshPast();
  };
  /** Drop the reply, or put back what was in the box before the edit. */
  function leaveAbout() {
    if (about?.kind === "edit") {
      setInput(about.draft.text);
      setAttachments(about.draft.attachments);
    }
    setAbout(null);
  }
  const sendTyped = () =>
    void send(input, undefined, false, about?.kind === "edit" ? { index: about.index, replyTo: about.replyTo } : undefined);
  /** The question nobody answered: it was stopped, or it failed. */
  const unanswered = !busy && turns[turns.length - 1]?.role === "user" ? turns.length - 1 : null;

  // Reading the vehicle needs one; looking at a picture does not, and neither
  // does asking more about what was already said.
  const canAsk = !otherCar && (connected || attachments.length > 0 || turns.length > 0);
  const nothingToSend = !input.trim() && !attachments.length;
  const placeholder = connected
    ? "Ask about this vehicle…"
    : turns.length ? "Ask more about this…"
    : canAsk ? "Ask about your picture…" : "Connect, or add a photo";
  const clear = () => { conversation.clear(); setAttachProblem(null); setAbout(null); setInput(""); };
  const aboutBar = <AboutBar about={about} onLeave={leaveAbout} />;
  const actions = (t: Turn, i: number) => (
    <MessageActions
      from={t.role}
      text={t.content}
      disabled={busy || !!otherCar}
      onEdit={() => edit(i)}
      onAgain={() => askAgain(i)}
      onReply={() => reply(i)}
    />
  );
  const attachButton = (
    <AttachButton
      phone={phone}
      disabled={busy}
      attachments={attachments}
      onChange={(next, problem) => { setAttachments(next); setAttachProblem(problem); }}
    />
  );
  const tray = (
    <AttachmentTray
      agent={agent}
      attachments={attachments}
      problem={attachProblem}
      onRemove={(id) => { setAttachments((all) => all.filter((a) => a.id !== id)); setAttachProblem(null); }}
    />
  );
  const pastChats = (
    <PastChats chats={past} open={chatId} disabled={busy} onOpen={openChat} onDelete={deleteChat} />
  );
  /** Under an empty conversation: the way back into the last few. */
  const recent = !turns.length && !listing && past.length > 0 && (
    <div className="past-recent">
      <h3>Pick up where you left off</h3>
      {[...past].sort((a, b) => Number(b.this_car) - Number(a.this_car)).slice(0, 3).map((c) => (
        <button key={c.id} className="menu-row" onClick={() => void openChat(c.id).catch((e) => setError(describeError(e)))}>
          <span className="menu-label">{c.title || "A photo or video"}</span>
          <span className="menu-detail">{[c.car, dateTime(c.updated_at)].filter(Boolean).join(" · ")}</span>
        </button>
      ))}
      <button onClick={() => setListing(true)}><Glyph name="clock" size={18} />All past chats</button>
    </div>
  );
  const aboutOther = otherCar && (
    <div className="ask-other">
      <span>{otherCar}</span>
      <button onClick={clear}>New chat</button>
    </div>
  );
  const looking = !!turns[turns.length - 1]?.attachments?.length;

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
                  label: "New chat",
                  detail: "Start again. This one stays in Past chats.",
                  onSelect: clear,
                  disabled: busy,
                },
                {
                  label: "Past chats",
                  detail: "Open or delete one, about any car.",
                  onSelect: () => setListing(true),
                },
              ]}
            />
          )}
        </div>
      )}
      {phone && (
        <Sheet open={listing} onClose={() => setListing(false)} title="Past chats" tall>{pastChats}</Sheet>
      )}
      {!phone && listing && (
        <div className="ask-list past-pane" style={{ flex: 1, overflowY: "auto", padding: 16, minHeight: 0 }}>
          <div className="card">
            <div className="past-head">
              <strong>Past chats</strong>
              <button onClick={() => setListing(false)}>Back to the chat</button>
            </div>
            {pastChats}
          </div>
        </div>
      )}
      <div ref={listRef} hidden={!phone && listing} className="ask-list" style={{ flex: 1, overflowY: "auto", padding: 16, minHeight: 0 }}>
        <PaneIntro kind="concept" id="ask" />
        {!turns.length && phone && (
          <div className="ask-empty">
            <strong>Ask about this vehicle</strong>
            <p className="muted">
              It reads whatever it needs to answer, and says so when it is going on general
              knowledge instead of a measurement. You can also show it a photo or a short video.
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
                Connect to a vehicle first, or add a photo or video below.
              </div>
            )}
          </div>
        )}

        {recent}

        {turns.map((t, i) => phone && t.role === "user" ? (
          // A question is a bubble on the right, the way every messaging app
          // draws the person's own side.
          <div key={i} className="ask-mine">
            <div className="ask-bubble-user">
              {t.replyTo && <div className="ask-quote">{t.replyTo}</div>}
              <SentPictures attachments={t.attachments} />{renderInline(t.content)}
              {t.hadSent && <div className="ask-had">Sent with {t.hadSent}, not kept</div>}
            </div>
            {actions(t, i)}
          </div>
        ) : (
          <div key={i} className={`card${phone ? " ask-card" : ""}`} style={phone ? undefined : {
            borderLeft: t.role === "user" ? "3px solid var(--accent)" : "3px solid var(--line)",
          }}>
            <div className="faint ask-who" style={phone ? undefined : { fontSize: 11, textTransform: "uppercase", letterSpacing: "0.06em", marginBottom: 4 }}>
              {t.role === "user" ? "you" : "ai mechanic"}
            </div>
            {t.replyTo && <div className="ask-quote">{t.replyTo}</div>}
            <SentPictures attachments={t.attachments} />
            <div style={{ whiteSpace: "pre-wrap" }}>{renderInline(t.content)}</div>
            {t.hadSent && <div className="ask-had">Sent with {t.hadSent}, not kept</div>}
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
            {actions(t, i)}
          </div>
        ))}

        {busy && (
          <div className={`card${phone ? " ask-card" : ""}`}>
            <Spinner
              label={looking ? "Looking at what you sent and thinking" : agent.council?.length ? "Reading the vehicle and asking the council" : "Reading the vehicle and thinking"}
            />
          </div>
        )}

        {/* Under the conversation rather than beside the box: these are things
            to ask next, and they belong where the last answer ended. */}
        {!busy && !phone && <Suggestions turns={turns} connected={connected} busy={busy} onPick={send} />}

        <ErrorBanner error={error} />
        {unanswered !== null && !otherCar && (
          <div className="ask-unanswered">
            {!error && <span className="faint">No answer yet.</span>}
            <button className="primary" onClick={() => askAgain(unanswered)}><Glyph name="refresh" size={18} />Try again</button>
          </div>
        )}
        {before && !busy && (
          <div className="ask-unanswered">
            <span className="faint">Asking that again took out what came after it.</span>
            <button onClick={undo}>Undo</button>
          </div>
        )}
      </div>

      {phone && (
        <PhoneComposer
          turns={turns}
          connected={connected}
          canAsk={canAsk}
          canSend={canAsk && !nothingToSend}
          placeholder={placeholder}
          attachButton={attachButton}
          tray={tray}
          showChips={!attachments.length && !about}
          busy={busy}
          input={input}
          boxRef={boxRef}
          aboutBar={<>{aboutOther}{aboutBar}</>}
          onInput={setInput}
          onSend={sendTyped}
          onStop={() => stopper.current?.abort()}
        />
      )}

      {!phone && (
      <div style={{ borderTop: "1px solid var(--line)", padding: 12, flex: "0 0 auto" }}>
        {aboutOther}
        {aboutBar}
        {tray}
        <div className="row">
          {attachButton}
          <input
            type="text"
            style={{ flex: 1 }}
            value={input}
            placeholder={connected ? "Ask anything about this vehicle…" : placeholder}
            disabled={busy || !canAsk}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                sendTyped();
              }
            }}
          />
          {busy ? (
            <button onClick={() => stopper.current?.abort()}>Stop</button>
          ) : (
            <button className="primary" onClick={sendTyped} disabled={!canAsk || nothingToSend}>
              Ask
            </button>
          )}
          {turns.length > 0 && (
            <button onClick={clear} disabled={busy}>
              New chat
            </button>
          )}
          {(past.length > 0 || turns.length > 0) && !listing && (
            <button onClick={() => setListing(true)}>Past chats</button>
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
  canAsk,
  canSend,
  placeholder,
  attachButton,
  tray,
  showChips,
  busy,
  input,
  boxRef,
  aboutBar,
  onInput,
  onSend,
  onStop,
}: {
  turns: Turn[];
  connected: boolean;
  canAsk: boolean;
  canSend: boolean;
  placeholder: string;
  attachButton: React.ReactNode;
  tray: React.ReactNode;
  /** Off while a picture is attached or a message replied to or changed: the
   *  chips ask about something else. */
  showChips: boolean;
  busy: boolean;
  input: string;
  boxRef: React.RefObject<HTMLTextAreaElement>;
  /** What the next message replies to, or which question it replaces. */
  aboutBar: React.ReactNode;
  onInput: (text: string) => void;
  onSend: () => void;
  onStop: () => void;
}) {
  const chips: Suggestion[] = !connected || busy || !showChips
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
      {aboutBar}
      {tray}
      <div className="ask-compose-row">
        {attachButton}
        <textarea
          ref={boxRef}
          rows={1}
          className="ask-box"
          value={input}
          enterKeyHint="send"
          placeholder={placeholder}
          aria-label="Your question"
          disabled={busy || !canAsk}
          onChange={(e) => onInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              onSend();
            }
          }}
        />
        {busy ? (
          <button className="ask-send" aria-label="Stop" onClick={onStop}>
            <span aria-hidden="true" className="ask-stop" />
          </button>
        ) : (
          <button className="primary ask-send" aria-label="Send" onClick={onSend} disabled={!canSend}>
            <span aria-hidden="true">↑</span>
          </button>
        )}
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
