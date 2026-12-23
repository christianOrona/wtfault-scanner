import {useIsPhone} from "../hooks/useIsPhone";
import { Glyph } from "./Instruments";
// The Garage: every car this app has met.
//
// Each car was always kept apart in the database, by VIN, with its visits and
// what was learned about it, but nothing showed that. Connecting a second car
// looked like the first had been forgotten. This is the view of it.
//
// Old cars often cannot report a VIN, and each visit to one starts a new,
// nameless car. Rather than ask "which car is this?" on every connect, those
// visits show here as cars without a VIN, and the owner either names one or
// says which of their cars it was.

import { useCallback, useEffect, useState } from "react";
import { api, describeError } from "../api/client";
import type { GarageCar } from "../api/types";
import { CarKnowledge } from "./CarKnowledge";
import { KnowledgeQuestionList } from "./KnowledgeQuestions";
import { Sheet } from "./phone";
import { ErrorBanner, Spinner } from "./primitives";
import { dateTime } from "./CompareSessions";

/** What a car is called on screen. */
export function carName(c: Pick<GarageCar, "nickname" | "year" | "make" | "model">): string {
  if (c.nickname) return c.nickname;
  const words = [c.year, c.make, c.model].filter(Boolean).join(" ");
  return words || "Car without a VIN";
}

function day(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
}

export function GaragePane({ onChanged }: { onChanged?: () => void }) {
  const phone=useIsPhone();
  const [cars, setCars] = useState<GarageCar[] | null>(null);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setCars((await api.garage()).cars);
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  async function act(work: () => Promise<unknown>) {
    setError(null);
    try {
      await work();
      await load();
      onChanged?.();
    } catch (e) {
      setError(describeError(e));
    }
  }

  const known = (cars ?? []).filter((c) => c.vin);

  return (
    <div className="pane garage">
      <div className="section">
        <div className="row" style={{ justifyContent: "space-between" }}>
          <h2>{phone?"Garage":"Saved vehicles"}</h2>
          <button onClick={() => void load()} disabled={busy}>{!phone&&<Glyph name="refresh" size={19}/>}{busy ? <Spinner /> : "Refresh"}</button>
        </div>
        <p className="muted garage-intro">
          Every car this app has connected to. Each one keeps its own visits, codes and what was learned about it.
        </p>
        <ErrorBanner error={error} />
        <KnowledgeQuestionList onChanged={() => { void load(); onChanged?.(); }} />
        {cars === null && !error && <Spinner label="Opening the garage" />}
        {cars?.length === 0 && (
          <div className="card muted">No cars yet. Connect to one and it will be kept here.</div>
        )}
        <div className="garage-list">
          {cars?.map((c) => (
            <CarCard
              key={c.id}
              car={c}
              others={known.filter((k) => k.id !== c.id)}
              onRename={(name) => act(() => api.renameCar(c.id, name))}
              onMerge={(into) => act(() => api.mergeCar(c.id, into))}
              onLearned={() => void load()}
            />
          ))}
        </div>
      </div>
    </div>
  );
}

function CarCard({
  car,
  others,
  onRename,
  onMerge,
  onLearned,
}: {
  car: GarageCar;
  others: GarageCar[];
  onRename: (name: string | null) => Promise<void>;
  onMerge: (into: string) => Promise<void>;
  /** Something known about the car was hidden, brought back or undone. */
  onLearned: () => void;
}) {
  const [knows, setKnows] = useState(false);
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(car.nickname ?? "");
  const [merging, setMerging] = useState(false);
  const [into, setInto] = useState("");
  const noVin = !car.vin;
  const described = [car.year, car.make, car.model].filter(Boolean).join(" ");

  async function save() {
    await onRename(name.trim() || null);
    setEditing(false);
  }

  return (
    <div className={`card garage-car${car.connected ? " connected" : ""}`}>
      <div className="garage-car-head">
        <div>
          <div className="garage-car-name"><span className="desktop-only"><Glyph name="car" size={19}/></span>{carName(car)}</div>
          <div className="faint garage-car-sub">
            {car.nickname && described ? `${described} · ` : ""}
            {car.vin ? <span className="mono">VIN …{car.vin.slice(-8)}</span> : `No VIN · first seen ${day(car.first_seen)}`}
          </div>
        </div>
        {car.connected && <span className="tag confirmed">Connected</span>}
      </div>

      <div className="garage-car-facts">
        <span>{car.session_count} visit{car.session_count === 1 ? "" : "s"}</span>
        <span>last {dateTime(car.last_seen)}</span>
        {car.finding_count > 0 && <span>{car.finding_count} thing{car.finding_count === 1 ? "" : "s"} learned</span>}
      </div>

      {car.latest_codes.length > 0 ? (
        <div className="garage-car-codes">
          <span className="faint">Last codes:</span>
          {car.latest_codes.map((code) => <span key={code} className="tag mono">{code}</span>)}
        </div>
      ) : (
        <div className="faint garage-car-codes">No codes on the last read.</div>
      )}

      {editing ? (
        <div className="garage-edit">
          <input
            autoFocus
            value={name}
            maxLength={60}
            placeholder={described || "e.g. Work truck"}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void save();
              if (e.key === "Escape") setEditing(false);
            }}
          />
          <button className="primary" onClick={() => void save()}>Save</button>
          <button onClick={() => setEditing(false)}>Cancel</button>
        </div>
      ) : merging ? (
        <div className="garage-edit">
          <select value={into} onChange={(e) => setInto(e.target.value)}>
            <option value="">Which car was it?</option>
            {others.map((o) => <option key={o.id} value={o.id}>{carName(o)}</option>)}
          </select>
          <button className="primary" disabled={!into} onClick={() => void onMerge(into)}>
            Move its visits there
          </button>
          <button onClick={() => setMerging(false)}>Cancel</button>
        </div>
      ) : (
        <div className="garage-actions">
          <button onClick={() => setEditing(true)}>{car.nickname ? "Rename" : noVin ? "Name it" : "Give it a name"}</button>
          {car.vin && car.finding_count > 0 && (
            <button onClick={() => setKnows(true)}>What it taught</button>
          )}
          {noVin && others.length > 0 && (
            <button onClick={() => setMerging(true)}>It's one of my cars</button>
          )}
        </div>
      )}
      {car.vin && (
        <Sheet open={knows} onClose={() => setKnows(false)} title={carName(car)} tall>
          <CarKnowledge vin={car.vin} onChanged={onLearned} />
        </Sheet>
      )}
    </div>
  );
}
