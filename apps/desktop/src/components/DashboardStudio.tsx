import { useState } from "react";
import type { DashTile, DecodedValue, SupportedPid } from "../api/types";
import { colors, Dial, Glyph, instrument, scale } from "./Instruments";
import { defaultTile, fractionOf, warningOf } from "./DashboardEditor";
import { describeError } from "../api/client";

type Presets = Record<string, DashTile[]>;
type Props = {
  initial?:string;
  tiles: DashTile[];
  signals: SupportedPid[];
  latest?: Record<string, DecodedValue>;
  active: string;
  presets: Presets;
  save: (name: string, tiles: DashTile[], presets: Presets) => Promise<void>;
};
const layouts = ["Focus", "Daily drive", "Towing", "Diagnostics"];

export function DashboardStudio({ initial, tiles, signals, latest, active, presets, save }: Props) {
  const ids = Array.from(new Set(signals.map((s) => s.signal_id!)));
  const pid = (id: string) => signals.find((s) => s.signal_id === id);
  const label = (id: string) => pid(id)?.name || id.replaceAll("_", " ");
  const [name, setName] = useState(initial??active);
  function suggested(layout: string) {
    const preferred =
      layout === "Towing"
        ? ["trans", "coolant", "load", "boost", "temp"]
        : ["rpm", "speed", "coolant", "load", "volt", "intake_air"];
    const order = new Set([...preferred.map((k) => ids.find((id) => id.includes(k))), ...ids]);
    return Array.from(order)
      .filter((id): id is string => !!id)
      .slice(0, layout === "Focus" ? 2 : layout === "Diagnostics" ? 6 : 4)
      .map((id, i) => ({ ...defaultTile(id, i), us: !!tiles[0]?.us }));
  }
  const [book, setBook] = useState<Presets>(() => ({
    ...(!Object.keys(presets).length ? Object.fromEntries(layouts.map((k) => [k, suggested(k)])) : {}),
    ...presets,
    [active]: tiles,
  }));
  const [list, setList] = useState(()=>{
    const target=initial ? book[initial]?.filter(t=>pid(t.signal)):undefined;
    return target?.length?target:tiles;
  });
  const [edit, setEdit] = useState(-1);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const us = !!list[0]?.us;
  const make = (id: string, i: number) => ({ ...defaultTile(id, i), style: "dial" as const, us });
  const patch = (i: number, part: Partial<DashTile>) =>
    setList(list.map((t, j) => (i === j ? { ...t, ...part } : t)));
  const move = (i: number, j: number) => {
    if (i < 0 || j < 0 || i >= list.length || j >= list.length) return;
    const next = list.slice();
    next.splice(j, 0, ...next.splice(i, 1));
    setList(next);
    setEdit(-1);
  };
  function resize(n: number) {
    const shown = list.filter((t) => t.car);
    const rest = list.filter((t) => !t.car);
    const more = ids.filter((id) => !list.some((t) => t.signal === id)).map(make);
    // Keep phone-only readings even when shrinking the projected set.
    const all = [...shown, ...rest, ...more].slice(0, Math.max(n, list.length));
    setList(all.map((t, i) => ({ ...t, car: i < n })));
    setEdit(-1);
  }
  function select(next: string) {
    const copy = { ...book, [name]: list };
    if (next === "") {
      next = "Custom";
      for (let n = 2; Object.prototype.hasOwnProperty.call(copy, next); n++) next = "Custom " + n;
    }
    let target = Object.prototype.hasOwnProperty.call(copy, next)
      ? copy[next].filter((t) => pid(t.signal))
      : [];
    if (!target.length && layouts.includes(next)) target = suggested(next);
    setBook(copy);
    setName(next);
    setList(target.length ? target : list);
    setEdit(-1);
    setError("");
  }
  const car = list.filter((t) => t.car);
  const others = ids.filter((id) => !list.some((t) => t.signal === id));
  const [rename, setRename] = useState("");
  const invalid = (t: DashTile) => t.low != null && t.high != null && t.low >= t.high;
  async function commit() {
    const key = rename.trim() || name;
    const updated = { ...book };
    if (key !== name && Object.prototype.hasOwnProperty.call(updated, key)) {
      setError("Choose a different name.");
      return;
    }
    delete updated[name];
    const next = { ...updated, [key]: list };
    if (Object.keys(next).length > 12) {
      setError("Keep up to 12 dashboards.");
      return;
    }
    if (Object.values(next).some((items) => items.some(invalid))) {
      setError("Set each upper limit above its lower limit.");
      return;
    }
    setBusy(true);
    try {
      await save(key, list, next);
    } catch (e) {
      setError(describeError(e).message);
      setBusy(false);
    }
  }
  return (
    <div className="studio">
      <label>
        Dashboard for this vehicle
        <select
          value={name}
          onChange={(e) => {
            select(e.target.value);
            setRename("");
          }}
        >
          {Array.from(new Set([name, ...Object.keys(book)])).map((k) => (
            <option key={k}>{k}</option>
          ))}
          {Object.keys(book).length < 12 && <option value="">+ New from current</option>}
        </select>
      </label>
      <div className="studio-line studio-rename">
        <input
          aria-label="Rename dashboard"
          placeholder="Rename dashboard"
          maxLength={32}
          value={rename}
          onChange={(e) => setRename(e.target.value)}
        />
        <button onClick={() => setList(list.map((t) => ({ ...t, us: !us })))} aria-label="Change units">
          {us ? "US" : "Metric"}
        </button>
      </div>
      <div className="studio-line">
        {[2, 4, 6].map((n, i) => (
          <button key={n} disabled={ids.length < n} aria-pressed={car.length === n} onClick={() => resize(n)}>
            <Glyph name="grid" size={17} />
            {["Focus", "Classic", "Dense"][i]} · {n}
          </button>
        ))}
      </div>
      <div
        className="studio-preview"
        style={{
          gridTemplateColumns: "repeat(" + Math.max(1, car.length > 4 ? 3 : car.length) + ",minmax(0,1fr))",
        }}
      >
        {car.slice(0, 6).map((t) => {
          const v = latest?.[t.signal];
          const number =
            v && (v.value.type === "number" || v.value.type === "integer") ? v.value.value : null;
          const units = scale(v?.unit ?? pid(t.signal)?.unit, t.us);
          return (
            <button key={t.signal} onClick={() => setEdit(list.indexOf(t))}>
              {t.style === "dial" ? (
                <Dial tile={t} warn={!!warningOf(t, v ?? null)} fraction={v ? fractionOf(t, v) : null} />
              ) : (
                <span style={{ color: t.color || instrument(t.signal)[1] }}>
                  <Glyph
                    name={
                      t.style === "number"
                        ? instrument(t.signal)[0]
                        : t.style === "bar"
                          ? "features"
                          : "trend"
                    }
                  />
                </span>
              )}
              <b>
                {number == null ? "—" : units.show(number)} {units.label}
              </b>
              <small>{label(t.signal)}</small>
            </button>
          );
        })}
      </div>
      <small>
        Android Auto · {car.length} of 6 selected. Dashes mean no sample yet. Your display sets the spacing.
      </small>
      {list.map((t, i) => {
        const [symbol, color] = instrument(t.signal);
        const units = scale(pid(t.signal)?.unit, t.us);
        return (
          <div
            key={t.signal}
            className="studio-tile"
            draggable
            onDragStart={(e) => e.dataTransfer.setData("text/plain", String(i))}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
              e.preventDefault();
              const id = e.dataTransfer.getData("text/plain");
              if (/^\d+$/.test(id)) move(Number(id), i);
            }}
          >
            <div className="studio-line">
              <button aria-expanded={edit === i} onClick={() => setEdit(edit === i ? -1 : i)}>
                <span style={{ color: t.color || color }}>
                  <Glyph name={symbol} />
                </span>
                <span>
                  {label(t.signal)}
                  <small>
                    {t.car ? "Car + phone" : "Phone only"} · {units.label}
                  </small>
                </span>
              </button>
              <button aria-label="Move up" disabled={!i} onClick={() => move(i, i - 1)}>
                <Glyph name="up" />
              </button>
              <button aria-label="Move down" disabled={i === list.length - 1} onClick={() => move(i, i + 1)}>
                <Glyph name="down" />
              </button>
            </div>
            {edit === i && (
              <div className="studio-fields">
                <label>
                  Reading
                  <select
                    value={t.signal}
                    onChange={(e) => patch(i, { signal: e.target.value, low: null, high: null })}
                  >
                    {[t.signal, ...others].map((id) => (
                      <option key={id} value={id}>
                        {label(id)}
                      </option>
                    ))}
                  </select>
                </label>
                <div className="studio-line">
                  {(["dial", "number", "bar", "spark"] as const).map((style, j) => (
                    <button key={style} aria-pressed={style === t.style} onClick={() => patch(i, { style })}>
                      {["Dial", "Number", "Bar", "Trend"][j]}
                    </button>
                  ))}
                </div>
                <div className="studio-line">
                  {colors.map((c, j) => (
                    <button
                      key={c}
                      aria-label={["Cyan", "Mint", "Amber", "Purple", "Pink", "White"][j]}
                      aria-pressed={c === (t.color || color)}
                      onClick={() => patch(i, { color: c })}
                    >
                      <i style={{ background: c }} />
                    </button>
                  ))}
                </div>
                <div className="studio-line">
                  {(["low", "high"] as const).map((k) => (
                    <label key={k + units.label}>
                      Warn {k === "low" ? "below" : "above"} {units.label}
                      <input
                        type="number"
                        step="any"
                        placeholder="Off"
                        defaultValue={t[k] == null ? "" : units.show(t[k]!)}
                        onChange={(e) =>
                          patch(i, {
                            [k]: Number.isFinite(e.target.valueAsNumber)
                              ? units.raw(e.target.valueAsNumber)
                              : null,
                          })
                        }
                      />
                    </label>
                  ))}
                </div>
                {invalid(t) && <p role="alert">Upper limit must exceed lower limit.</p>}
                <label>
                  <input
                    type="checkbox"
                    checked={t.car}
                    disabled={!t.car && car.length >= 6}
                    onChange={() => patch(i, { car: !t.car })}
                  />{" "}
                  Car screen
                </label>
                <label>
                  <input
                    type="checkbox"
                    checked={t.size === "wide"}
                    onChange={(e) => patch(i, { size: e.target.checked ? "wide" : "normal" })}
                  />{" "}
                  Wide tile
                </label>
                <button
                  disabled={list.length === 1}
                  onClick={() => {
                    setList(list.filter((x) => x !== t));
                    setEdit(-1);
                  }}
                >
                  Remove reading
                </button>
              </div>
            )}
          </div>
        );
      })}
      {others.length > 0 && list.length < 24 && (
        <select
          aria-label="Add reading"
          value=""
          onChange={(e) => {
            setList([...list, { ...make(e.target.value, list.length), car: car.length < 6 }]);
            setEdit(list.length);
          }}
        >
          <option value="">+ Add reading</option>
          {others.map((id) => (
            <option value={id} key={id}>
              {label(id)}
            </option>
          ))}
        </select>
      )}
      {error && <p role="alert">{error}</p>}
      <div className="studio-save">
        <button className="primary" disabled={busy || car.length > 6 || !list.length} onClick={commit}>
          {busy ? "Saving…" : "Save layout"}
        </button>
      </div>
    </div>
  );
}
