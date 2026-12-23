// What to look for and roughly where, for one finding.
//
// The question after "what is wrong?" is "what is that, and where is it?". This
// answers both as far as it honestly can: a drawing and a description of that
// KIND of part, and the area of a vehicle it is in. Both are true of every
// vehicle that has the part, because they follow from what the part is for.
// Neither is this vehicle's own layout, which nobody has measured, and one
// line under the picture says so.
//
// Everything shown comes from the core: `placement` is read from the trouble
// code or self-test the finding rests on, by the published ranges. Nothing here
// decides where anything is, and a finding the standard does not place renders
// nothing at all.

import { Suspense, lazy, useEffect, useId, useState } from "react";
import type { Part, Region } from "../api/types";
import type { BodyShape } from "../hologram/vehicles";
import { PartSketch, hasSketch } from "./PartSketch";
import { useIsPhone } from "../hooks/useIsPhone";

// Loaded when first needed: the 3D library is most of a megabyte, and a scan
// with nothing to place never asks for it.
const VehicleHologram = lazy(() => import("./VehicleHologram"));

export interface Placed {
  region?: Region | null;
  part?: Part | null;
}

/** Whether there is anything to show for this. */
export function isPlaced(p: Placed | null | undefined): boolean {
  return !!p && (!!p.part || (!!p.region && p.region !== "unknown"));
}

// On a phone, one picture open at a time.
//
// Each picture is a WebGL context, and a phone's browser gives a page only a
// handful before it starts dropping the oldest. A report with six findings
// that drew six turning vehicles at once was also six animations fighting for
// the same small screen and battery. So on a phone a picture is drawn only
// when asked for, and asking for one puts away whichever was open.
let openId: string | null = null;
const listeners = new Set<() => void>();
function setOpen(id: string | null) {
  openId = id;
  listeners.forEach((l) => l());
}

function useOnlyOpen(id: string): [boolean, (open: boolean) => void] {
  const [, bump] = useState(0);
  useEffect(() => {
    const l = () => bump((n) => n + 1);
    listeners.add(l);
    return () => {
      listeners.delete(l);
      // Unmounted while open: nothing is open any more.
      if (openId === id) openId = null;
    };
  }, [id]);
  return [openId === id, (open) => setOpen(open ? id : openId === id ? null : openId)];
}

export function WhereItIs({
  placed,
  what,
  shape,
}: {
  /** What to draw the car as, when that is known. */
  shape?: BodyShape;
  placed: Placed | null | undefined;
  /** What the finding calls it, used when no kind of part is named. */
  what: string;
}) {
  const phone = useIsPhone();
  const id = useId();
  const [open, setShown] = useOnlyOpen(id);
  if (!placed || !isPlaced(placed)) return null;
  if (phone && !open) {
    const name = placed.part?.name ?? what;
    return (
      <button
        className="pc-where-button"
        onClick={() => setShown(true)}
        aria-expanded={false}
      >
        <span className="pc-where-q">Where is it?</span>
        <span className="pc-where-name">{name}</span>
      </button>
    );
  }
  return <WherePicture placed={placed} what={what} shape={shape} onHide={phone ? () => setShown(false) : undefined} />;
}

function WherePicture({
  placed,
  what,
  shape,
  onHide,
}: {
  shape?: BodyShape;
  placed: Placed;
  what: string;
  /** On a phone, the way to put the picture away again. */
  onHide?: () => void;
}) {
  const { part } = placed;
  const region: Region = part?.zone ?? placed.region ?? "unknown";
  const sketch = part ? (part.sketch ?? part.id) : null;

  return (
    <div className="where">
      {onHide && (
        <button className="mini pc-where-hide" onClick={onHide} aria-expanded={true}>
          Hide picture
        </button>
      )}
      {/* The vehicle first and full width: it is what somebody looks at. What
          the part is and how to find it sits under it, in words. */}
      <Suspense fallback={<div className="holo holo-loading">Drawing the vehicle…</div>}>
        <VehicleHologram region={region} partId={part?.id ?? null} what={part?.name ?? what} startShape={shape} />
      </Suspense>
      {part && (
        <div className="where-part">
          {hasSketch(sketch) && <PartSketch id={sketch!} name={part.name} />}
          <div>
            <div className="where-name">{part.name}</div>
            <div className="where-text">{part.looks_like}</div>
            <div className="where-text">
              <span className="faint">Where to look: </span>
              {part.find_it}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
