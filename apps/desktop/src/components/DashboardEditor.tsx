// Arranging the Live dashboard: order, how each reading is drawn, when it
// should warn, and which ones go on the Android Auto screen.
//
// Buttons move tiles rather than dragging them. On a phone a drag fights the
// page's own scrolling, and the person doing this is often sitting in the car
// with one hand free.
//
// The layout is saved per car (by VIN) on the core, not in the browser, so the
// car screen reads the same arrangement.

import { scale } from "./Instruments";
import type { DashTile, DecodedValue } from "../api/types";

/** How many tiles the car screen shows. Android Auto's grid holds six. */
export const CAR_SCREEN_TILES = 6;

/** A tile for a signal nobody has arranged yet. */
export function defaultTile(signal: string, index: number): DashTile {
  return { signal, style: "dial", size: "normal", low: null, high: null, car: index < CAR_SCREEN_TILES };
}

/** The tiles for what is selected, in order, keeping any settings already made. */
export function tilesFor(selected: string[], saved: Record<string, DashTile>): DashTile[] {
  return selected.map((signal, i) => saved[signal] ?? defaultTile(signal, i));
}

/** Read a saved list back into the per-signal map the screen keeps. */
export function byTile(tiles: DashTile[]): Record<string, DashTile> {
  const out: Record<string, DashTile> = {};
  for (const t of tiles) out[t.signal] = t;
  return out;
}

/**
 * What a reading past its limits says about itself, or null when it is inside
 * them or not a number. Said in words, because colour alone does not reach
 * everyone and a glance at a phone in a car is not the moment for a legend.
 */
export function warningOf(tile: DashTile | undefined, value: DecodedValue | null): string | null {
  if (!tile || !value) return null;
  if (value.value.type !== "number" && value.value.type !== "integer") return null;
  const n = value.value.value;
  const units=scale(value.unit,tile.us);
  const unit=units.label?" "+units.label:"";
  if (tile.high != null && n > tile.high) return `above ${units.show(tile.high)}${unit}`;
  if (tile.low != null && n < tile.low) return `below ${units.show(tile.low)}${unit}`;
  return null;
}

/**
 * Where a reading sits between its limits, 0 to 1, for the bar style.
 *
 * The owner's own limits first, since they are what the bar is for; then the
 * decoder's valid range; null when neither gives a scale.
 */
export function fractionOf(tile: DashTile | undefined, value: DecodedValue | null): number | null {
  if (!value || (value.value.type !== "number" && value.value.type !== "integer")) return null;
  const lo = tile?.low ?? value.valid_range?.min;
  const hi = tile?.high ?? value.valid_range?.max;
  if (lo == null || hi == null || hi <= lo) return null;
  return Math.min(1, Math.max(0, (value.value.value - lo) / (hi - lo)));
}

function numberOrNull(text: string): number | null {
  if (text.trim() === "") return null;
  const n = Number(text);
  return Number.isFinite(n) ? n : null;
}

export function DashboardEditor({
  tiles,
  nameOf,
  onChange,
  onDone,
  saving,
}: {
  tiles: DashTile[];
  nameOf: (signal: string) => string;
  onChange: (tiles: DashTile[]) => void;
  onDone: () => void;
  saving: boolean;
}) {
  function set(i: number, patch: Partial<DashTile>) {
    onChange(tiles.map((t, j) => (j === i ? { ...t, ...patch } : t)));
  }
  function move(i: number, by: -1 | 1) {
    const j = i + by;
    if (j < 0 || j >= tiles.length) return;
    const next = [...tiles];
    [next[i], next[j]] = [next[j]!, next[i]!];
    onChange(next);
  }
  const onCar = tiles.filter((t) => t.car).length;

  return (
    <div className="dash-editor">
      <p className="faint dash-editor-note">
        Saved for this car. Tiles marked <strong>Car screen</strong> show on Android Auto, the first{" "}
        {CAR_SCREEN_TILES} of them ({onCar} marked).
      </p>
      {!tiles.length && <div className="faint">Choose some readings first.</div>}
      {tiles.map((t, i) => (
        <div key={t.signal} className="dash-row">
          <div className="dash-row-head">
            <span className="dash-row-name">{nameOf(t.signal)}</span>
            <span className="dash-row-move">
              <button className="mini" aria-label="Move up" disabled={i === 0} onClick={() => move(i, -1)}>↑</button>
              <button className="mini" aria-label="Move down" disabled={i === tiles.length - 1} onClick={() => move(i, 1)}>↓</button>
            </span>
          </div>
          <div className="dash-row-fields">
            <label>
              <span>Show as</span>
              <select value={t.style} onChange={(e) => set(i, { style: e.target.value as DashTile["style"] })}>
                <option value="dial">Dial on phone and car</option>
                <option value="number">Number</option>
                <option value="bar">Number and bar</option>
                <option value="spark">Number and trend</option>
              </select>
            </label>
            <label>
              <span>Size</span>
              <select value={t.size} onChange={(e) => set(i, { size: e.target.value as DashTile["size"] })}>
                <option value="normal">Normal</option>
                <option value="wide">Wide</option>
              </select>
            </label>
            <label>
              <span>Warn below</span>
              <input
                type="number"
                inputMode="decimal"
                defaultValue={t.low ?? ""}
                onBlur={(e) => set(i, { low: numberOrNull(e.target.value) })}
              />
            </label>
            <label>
              <span>Warn above</span>
              <input
                type="number"
                inputMode="decimal"
                defaultValue={t.high ?? ""}
                onBlur={(e) => set(i, { high: numberOrNull(e.target.value) })}
              />
            </label>
            <label className="dash-row-car">
              <input type="checkbox" checked={t.car} onChange={(e) => set(i, { car: e.target.checked })} />
              <span>Car screen</span>
            </label>
          </div>
        </div>
      ))}
      <div className="dash-editor-foot">
        <button className="primary" onClick={onDone} disabled={saving}>{saving ? "Saving…" : "Done"}</button>
      </div>
    </div>
  );
}
