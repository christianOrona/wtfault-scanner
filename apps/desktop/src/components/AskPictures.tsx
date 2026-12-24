// Photos and videos in Ask: the button that adds them, what is about to be
// sent, and what was sent.

import { useRef, useState } from "react";
import type { AgentStatus } from "../api/types";
import { attach, type Attachment } from "../media/pictures";
import { Glyph } from "./Instruments";
import { Sheet } from "./phone";

/**
 * The camera button.
 *
 * On a phone it opens a sheet, because taking a photo, filming and choosing
 * one already taken are three different things to Android. On a computer they
 * are all the same file dialog, so it goes straight there.
 */
export function AttachButton({
  phone,
  disabled,
  attachments,
  onChange,
}: {
  phone: boolean;
  disabled: boolean;
  attachments: Attachment[];
  onChange: (next: Attachment[], problem: string | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const [working, setWorking] = useState(false);
  const photo = useRef<HTMLInputElement>(null);
  const video = useRef<HTMLInputElement>(null);
  const choose = useRef<HTMLInputElement>(null);

  async function picked(input: HTMLInputElement) {
    const files = Array.from(input.files ?? []);
    // Cleared so that picking the same file again is still a change.
    input.value = "";
    if (!files.length) return;
    setWorking(true);
    try {
      const { attachments: next, problem } = await attach(attachments, files);
      onChange(next, problem);
    } catch (e) {
      onChange(attachments, e instanceof Error ? e.message : String(e));
    } finally {
      setWorking(false);
    }
  }

  const row = (name: string, label: string, detail: string, input: React.RefObject<HTMLInputElement>) => (
    <button className="menu-row" onClick={() => { setOpen(false); input.current?.click(); }}>
      <span className="menu-label"><Glyph name={name} size={20} /> {label}</span>
      <span className="menu-detail">{detail}</span>
    </button>
  );
  const input = (ref: React.RefObject<HTMLInputElement>, accept: string, camera: boolean) => (
    <input
      ref={ref}
      type="file"
      hidden
      accept={accept}
      multiple={!camera}
      {...(camera ? { capture: "environment" as const } : {})}
      onChange={(e) => void picked(e.currentTarget)}
    />
  );

  return (
    <>
      <button
        className="ask-attach"
        aria-label="Add a photo or video"
        aria-haspopup={phone ? "dialog" : undefined}
        disabled={disabled || working}
        onClick={() => (phone ? setOpen(true) : choose.current?.click())}
      >
        {working ? <span className="spin" /> : <Glyph name="camera" />}
        {!phone && <span>Photo or video</span>}
      </button>
      {/* Outside the sheet: they have to outlive it to report what was picked. */}
      {input(photo, "image/*", true)}
      {input(video, "video/*", true)}
      {input(choose, "image/*,video/*", false)}
      {phone && (
        <Sheet open={open} onClose={() => setOpen(false)} title="Show your mechanic">
          <div className="menu-list">
            {row("camera", "Take a photo", "A leak, a worn part, a light on the dash.", photo)}
            {row("record", "Record a short video", "The first 15 seconds, as still pictures. Sound is not sent.", video)}
            {row("grid", "Choose from your phone", "Up to 4 photos, or 1 video.", choose)}
          </div>
        </Sheet>
      )}
    </>
  );
}

const NOTICED = "wtfault.pictures-go-to";

/** Whose computers a picture would reach, as one line. Empty when none. */
function goesTo(agent: AgentStatus | null): string {
  return [agent?.provider, ...(agent?.council ?? [])]
    .filter((p) => p?.runs_on === "somebody_else")
    .map((p) => p!.label)
    .join(", ");
}

/** Remember that the person has sent a picture there, having been told. */
export function noticed(agent: AgentStatus | null) {
  try { localStorage.setItem(NOTICED, goesTo(agent)); } catch { /* private window */ }
}

/** What is attached and not sent yet, each with a way to take it off. */
export function AttachmentTray({
  agent,
  attachments,
  problem,
  onRemove,
}: {
  agent: AgentStatus | null;
  attachments: Attachment[];
  problem: string | null;
  onRemove: (id: number) => void;
}) {
  if (!attachments.length && !problem) return null;
  const to = goesTo(agent);
  let told = false;
  // Told again when it would go somewhere else than last time.
  try { told = localStorage.getItem(NOTICED) === to; } catch { /* private window */ }
  return (
    <div className="ask-tray">
      {attachments.length > 0 && (
        <div className="ask-tray-row">
          {attachments.map((a) => (
            <div key={a.id} className="ask-thumb">
              <Shown attachment={a} />
              <button
                className="ask-thumb-off"
                aria-label={a.kind === "photo" ? "Remove this photo" : "Remove this video"}
                onClick={() => onRemove(a.id)}
              >
                <span aria-hidden="true">✕</span>
              </button>
            </div>
          ))}
          {attachments[0].kind === "video" && attachments[0].fullSeconds > attachments[0].seconds + 0.5 && (
            <span className="faint">
              Only the first {Math.round(attachments[0].seconds)} of {Math.round(attachments[0].fullSeconds)} seconds are sent.
            </span>
          )}
        </div>
      )}
      {problem && <div className="ask-tray-note caution" role="status">{problem}</div>}
      {attachments.length > 0 && to && !told && (
        <div className="ask-tray-note" role="note">
          This goes to {to} and whoever runs the model, and they may keep it. Leave out license
          plates, faces and the VIN. Where it was taken is removed.
        </div>
      )}
    </div>
  );
}

/** One attachment as a picture. A video is its first still, and its length. */
function Shown({ attachment: a }: { attachment: Attachment }) {
  if (a.kind === "photo") return <img src={a.picture} alt="Attached photo" />;
  return (
    <>
      <img src={a.stills[0]} alt="Start of the attached video" />
      <span className="ask-length"><Glyph name="play" size={12} /> {Math.max(1, Math.round(a.seconds))} s</span>
    </>
  );
}

/** What went with a message, inside its bubble. */
export function SentPictures({ attachments }: { attachments?: Attachment[] }) {
  if (!attachments?.length) return null;
  return (
    <div className="ask-sent">
      {attachments.map((a) => <div key={a.id} className="ask-sent-one"><Shown attachment={a} /></div>)}
    </div>
  );
}
