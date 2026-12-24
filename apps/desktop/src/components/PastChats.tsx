// The chats kept on this device: a list to open one from, and to delete one.

import { useState } from "react";
import { describeError } from "../api/client";
import type { ChatInList } from "../api/types";
import { dateTime } from "./CompareSessions";
import { Glyph } from "./Instruments";
import { ErrorBanner } from "./primitives";

function about(c: ChatInList): string {
  return [
    c.car ?? (c.has_car ? "A car with no VIN" : null),
    dateTime(c.updated_at),
    c.questions === 1 ? "1 question" : `${c.questions} questions`,
  ].filter(Boolean).join(" · ");
}

/** This car's first, when one is connected. Otherwise simply the newest. */
function groups(chats: ChatInList[]): { name: string | null; chats: ChatInList[] }[] {
  const mine = chats.filter((c) => c.this_car);
  if (!mine.length) return [{ name: null, chats }];
  const others = chats.filter((c) => !c.this_car);
  return [{ name: "This car", chats: mine }, { name: "Everything else", chats: others }].filter((g) => g.chats.length);
}

export function PastChats({
  chats,
  open,
  disabled,
  onOpen,
  onDelete,
}: {
  chats: ChatInList[];
  /** The one on screen. */
  open: string | null;
  /** While an answer is being written. */
  disabled: boolean;
  onOpen: (id: string) => Promise<void>;
  onDelete: (id: string) => Promise<void>;
}) {
  const [asking, setAsking] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const act = async (what: Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await what;
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
      setAsking(null);
    }
  };
  return (
    <div className="past-chats">
      <ErrorBanner error={error} />
      {!chats.length && <p className="muted">Nothing here yet. Every chat is kept from now on, without its photos.</p>}
      {groups(chats).map((g) => (
        <div key={g.name ?? "all"} className="past-chats-group">
          {g.name && <h3>{g.name}</h3>}
          {g.chats.map((c) => asking === c.id ? (
            <div key={c.id} className="past-chat-sure">
              <span>Delete “{c.title}”? It goes from your other devices too.</span>
              <div className="row">
                <button className="danger" disabled={busy} onClick={() => void act(onDelete(c.id))}>Delete</button>
                <button disabled={busy} onClick={() => setAsking(null)}>Keep it</button>
              </div>
            </div>
          ) : (
            <div key={c.id} className="past-chat">
              <button
                className="menu-row"
                aria-current={open === c.id}
                disabled={busy || disabled}
                onClick={() => void act(onOpen(c.id))}
              >
                <span className="menu-label">{c.title || "A photo or video"}</span>
                <span className="menu-detail">{about(c)}</span>
              </button>
              <button
                className="past-chat-off"
                aria-label={`Delete the chat “${c.title}”`}
                disabled={busy || disabled}
                onClick={() => setAsking(c.id)}
              >
                <Glyph name="trash" size={20} />
              </button>
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}
