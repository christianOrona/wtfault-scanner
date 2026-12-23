// The result as a picture somebody can send or post.
//
// It says what kind of car it was and what was found, and nothing that says
// whose: no VIN, no mileage, no plate, no place, no date. The preview is the
// picture itself, so what is shared is exactly what was seen.

import { useEffect, useRef, useState } from "react";
import appIcon from "../assets/icon.png";
import { api, describeError } from "../api/client";
import type { CheckupSummary } from "../api/types";
import { savedNote } from "./exportFile";
import { glyphPath } from "./Instruments";
import { Sheet } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";

const SIZE = 1080;
const GLYPH_CHECK = glyphPath("check");
const PAD = 84;
const FONT = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';

/** The app's own colours, from the page, so the picture follows the theme. */
function colour(name: string, fallback: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;
}

/** Break text to a width, ending with an ellipsis when it does not all fit. */
function wrap(ctx: CanvasRenderingContext2D, text: string, width: number, most: number): string[] {
  const lines: string[] = [];
  let line = "";
  for (const word of text.split(/\s+/)) {
    const next = line ? `${line} ${word}` : word;
    if (ctx.measureText(next).width <= width || !line) {
      line = next;
      continue;
    }
    lines.push(line);
    line = word;
    if (lines.length === most) break;
  }
  if (lines.length < most) lines.push(line);
  else {
    let last = lines[most - 1];
    while (last && ctx.measureText(`${last}…`).width > width) last = last.slice(0, -1).trimEnd();
    lines[most - 1] = `${last}…`;
  }
  return lines;
}

function draw(canvas: HTMLCanvasElement, icon: HTMLImageElement, car: string, s: CheckupSummary) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const text = colour("--text", "#e8eef6");
  const dim = colour("--text-dim", "#97a6ba");
  const tone = colour(`--${s.headline.tone}`, "#29b6f6");
  const width = SIZE - PAD * 2;

  ctx.fillStyle = colour("--bg", "#080b11");
  ctx.fillRect(0, 0, SIZE, SIZE);
  ctx.fillStyle = tone;
  ctx.fillRect(0, 0, SIZE, 14);

  ctx.textBaseline = "alphabetic";
  let y = PAD + 72;
  ctx.fillStyle = text;
  ctx.font = `700 68px ${FONT}`;
  for (const line of wrap(ctx, car, width, 2)) { ctx.fillText(line, PAD, y); y += 80; }

  y += 34;
  ctx.fillStyle = tone;
  ctx.font = `700 60px ${FONT}`;
  for (const line of wrap(ctx, s.headline.text, width, 2)) { ctx.fillText(line, PAD, y); y += 72; }
  ctx.fillStyle = dim;
  ctx.font = `400 34px ${FONT}`;
  for (const line of wrap(ctx, s.headline.detail, width, 2)) { ctx.fillText(line, PAD, y); y += 46; }

  y += 40;
  // Nothing to list leaves room for the answer to be seen from across a room.
  if (!s.issues.length && s.headline.tone === "ok") {
    const size = 330;
    ctx.save();
    ctx.translate((SIZE - size) / 2, y - 10);
    ctx.scale(size / 24, size / 24);
    ctx.strokeStyle = tone;
    ctx.lineWidth = 1.6;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    ctx.stroke(new Path2D(GLYPH_CHECK));
    ctx.restore();
  }
  const shown = s.issues.slice(0, 3);
  for (const issue of shown) {
    ctx.fillStyle = issue.standing === "active" ? tone : dim;
    ctx.beginPath();
    ctx.arc(PAD + 10, y - 12, 10, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = text;
    ctx.font = `500 38px ${FONT}`;
    for (const line of wrap(ctx, issue.title, width - 46, 2)) { ctx.fillText(line, PAD + 46, y); y += 48; }
    y += 18;
  }
  if (s.issues.length > shown.length) {
    ctx.fillStyle = dim;
    ctx.font = `400 34px ${FONT}`;
    ctx.fillText(`and ${s.issues.length - shown.length} more`, PAD + 46, y);
  }

  const foot = SIZE - PAD;
  if (icon.complete && icon.naturalWidth) ctx.drawImage(icon, PAD, foot - 78, 92, 92);
  ctx.fillStyle = text;
  ctx.font = `600 38px ${FONT}`;
  ctx.fillText("Checked with WTFault Scanner", PAD + 116, foot - 34);
  ctx.fillStyle = dim;
  ctx.font = `400 28px ${FONT}`;
  ctx.fillText("Free: github.com/christianOrona/wtfault-scanner", PAD + 116, foot + 6);
}

export function ShareCheckup({
  car,
  summary,
  onClose,
}: {
  car: string;
  summary: CheckupSummary;
  onClose: () => void;
}) {
  const phone = useIsPhone();
  const canvas = useRef<HTMLCanvasElement>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    const icon = new Image();
    const paint = () => { if (canvas.current) draw(canvas.current, icon, car, summary); };
    icon.onload = paint;
    icon.src = appIcon;
    paint();
  }, [car, summary]);

  async function share() {
    setBusy(true);
    setFailed(null);
    try {
      const png = await new Promise<Blob | null>((done) => {
        if (canvas.current) canvas.current.toBlob(done, "image/png");
        else done(null);
      });
      if (!png) throw new Error("The picture could not be drawn.");
      const name = `wtfault-checkup-${car.replace(/[^A-Za-z0-9-]+/g, "-").slice(0, 60)}.png`;
      setNote(savedNote(await api.exportImage(name, png)));
    } catch (e) {
      setFailed(describeError(e).message);
    } finally {
      setBusy(false);
    }
  }

  const label = `${car}. ${summary.headline.text}. ${summary.issues.slice(0, 3).map((i) => i.title).join(". ")}`;
  return (
    <Sheet
      open
      tall
      onClose={onClose}
      title="Share result"
      footer={
        <button className="primary" onClick={() => void share()} disabled={busy}>
          {phone ? "Share picture" : "Save picture"}
        </button>
      }
    >
      <div className="ck-sheet">
        <canvas ref={canvas} width={SIZE} height={SIZE} className="ck-picture" role="img" aria-label={label} />
        <p className="muted">There is no VIN, mileage, date or place in it.</p>
        {note && <div className="banner ok"><span className="b-code">done</span><span>{note}</span></div>}
        {failed && <div className="banner error"><span className="b-code">not saved</span><span>{failed}</span></div>}
      </div>
    </Sheet>
  );
}
