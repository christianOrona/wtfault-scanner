// What can be done with a message in Ask: reply to an answer, change or repeat
// a question, copy either.

import { useState } from "react";
import type { About } from "./AskPane";
import { Glyph } from "./Instruments";

/** How much of an answer a reply carries. Enough to say which part is meant;
 *  the whole answer is in the conversation already. */
const EXCERPT = 300;

/** The start of `text`, cut at a word. */
export function excerpt(text: string): string {
  const t = text.trim().replace(/\s+/g, " ");
  if (t.length <= EXCERPT) return t;
  const cut = t.slice(0, EXCERPT);
  return `${cut.slice(0, Math.max(cut.lastIndexOf(" "), EXCERPT / 2)).trimEnd()}…`;
}

/** A webview can refuse the clipboard and still allow the older way, which
 *  copies what is selected. */
async function putOnClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const box = document.createElement("textarea");
    box.value = text;
    box.readOnly = true;
    box.style.cssText = "position:fixed;top:0;opacity:0";
    document.body.append(box);
    box.select();
    try {
      return document.execCommand("copy");
    } catch {
      return false;
    } finally {
      box.remove();
    }
  }
}

/** The row under a message. */
export function MessageActions({
  from,
  text,
  disabled,
  onEdit,
  onAgain,
  onReply,
}: {
  from: "user" | "assistant";
  text: string;
  /** While an answer is being written. Copying still works. */
  disabled: boolean;
  onEdit: () => void;
  onAgain: () => void;
  onReply: () => void;
}) {
  const [copied, setCopied] = useState<"yes" | "failed" | null>(null);
  const copy = async () => {
    setCopied((await putOnClipboard(text)) ? "yes" : "failed");
    setTimeout(() => setCopied(null), 2500);
  };
  return (
    <div className="ask-acts">
      {from === "assistant" ? (
        <button disabled={disabled} onClick={onReply}><Glyph name="reply" size={16} />Reply</button>
      ) : (
        <>
          <button disabled={disabled} onClick={onEdit}><Glyph name="edit" size={16} />Edit</button>
          <button disabled={disabled} onClick={onAgain}><Glyph name="refresh" size={16} />Resend</button>
        </>
      )}
      <button onClick={() => void copy()}>
        <Glyph name={copied === "yes" ? "check" : "copy"} size={16} />
        <span aria-live="polite">{copied === "yes" ? "Copied" : copied === "failed" ? "Could not copy" : "Copy"}</span>
      </button>
    </div>
  );
}

/** Above the box: what the next message is about, and a way out of it. */
export function AboutBar({ about, onLeave }: { about: About | null; onLeave: () => void }) {
  if (!about) return null;
  return (
    <div className="ask-about">
      <div className="ask-about-what">
        <strong>{about.kind === "reply" ? "Replying to" : "Changing your question"}</strong>
        <span className="faint">
          {about.kind === "reply" ? about.quote : "Sending it replaces the old one and what came after it."}
        </span>
      </div>
      <button className="ask-about-off" onClick={onLeave} aria-label={about.kind === "reply" ? "Do not reply to it" : "Keep the question as it was"}>
        <span aria-hidden="true">✕</span>
      </button>
    </div>
  );
}
