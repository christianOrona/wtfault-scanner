import { lazy, Suspense, useState, useEffect, useRef, type ReactNode } from "react";
import { api, describeError } from "../api/client";
import type { DecodedValue, Dtc, DtcData, ToolResult } from "../api/types";
import { Glyph, instrument, scale } from "./Instruments";
import { PageHeading } from "./shell/DesktopShell";
import type { Tab } from "./shell/tabs";
import type { BodyShape } from "../hologram/vehicles";
import { FailedResult, Warnings, formatScalar } from "./primitives";
const VehicleHologram = lazy(() => import("./VehicleHologram"));

export function Metrics({ values }: { values: DecodedValue[] }) {
  return (
    <div className="desk-metrics">
      {values.map((v) => {
        const [name, color] = instrument(v.signal_id);
        return (
          <div key={v.signal_id}>
            <span className="desk-icon" style={{ color }}>
              <Glyph name={name} />
            </span>
            <div>
              <small>{v.name}</small>
              <strong>{formatScalar(v.value)}</strong> {scale(v.unit).label}
              {v.out_of_range && <span className="tag confirmed">suspect</span>}
              {v.provenance.verification !== "verified" && (
                <span className="tag unverified">unchecked</span>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

export function DesktopInspection({
  top,
  shape,
  moduleKey,
  descriptor,
  onNavigate,
  onCount,
  canRead,
  onEvidence,
}: {
  /** The checkup: the answer for the whole car, above one module's detail. */
  top?: ReactNode;
  /** What to draw the car as, when that is known. */
  shape?: BodyShape;
  moduleKey: string | null;
  descriptor: string | null;
  onNavigate: (t: Tab) => void;
  onCount: (n: number) => void;
  canRead: boolean;
  onEvidence: (n: number) => void;
}) {
  const [codes, setCodes] = useState<ToolResult<DtcData> | null>(null);
  const [values, setValues] = useState<DecodedValue[]>([]);
  const [active, setActive] = useState<Dtc>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [time, setTime] = useState("");
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  async function read() {
    if (!moduleKey) return;
    setBusy(true);
    setError("");
    setValues([]);
    setActive(undefined);
    setCodes(null);
    setTime("");
    try {
      const r = await api.dtcs(moduleKey);
      if (!mounted.current) return;
      setCodes(r);
      setTime(new Date().toLocaleTimeString());
      if (r.success && r.data) {
        onCount(new Set(r.data.dtcs.map((d) => d.code)).size);
        setActive(r.data.dtcs[0]);
      }
      if (!canRead) return;
      const signals = await api.signals(moduleKey);
      if (!mounted.current) return;
      const pids =
        signals.data?.pids.filter(
          (p) =>
            p.decoder_available && p.signal_id && p.is_measurement !== false,
        ) ?? [];
      const ids = [
        "engine_rpm",
        "coolant_temp",
        "control_module_voltage",
        "engine_load",
        "vehicle_speed",
        "intake_air_temp",
      ]
        .map(
          (id) =>
            pids.find((p) => p.signal_id === id || p.stands_in_for === id)
              ?.signal_id,
        )
        .filter((id): id is string => !!id)
        .slice(0, 4);
      if (ids.length) {
        const sample = await api.read(moduleKey, ids);
        setValues(sample.values);
        if (!sample.success || sample.warnings.length)
          setError(
            sample.error?.message ||
              sample.warnings.map((w) => w.message).join(" · "),
          );
      } else
        setError(
          signals.error?.message ||
            "No supported snapshot readings on this module.",
        );
    } catch (e) {
      setError(describeError(e).message);
    } finally {
      setBusy(false);
    }
  }
  const findings = codes?.data?.dtcs ?? [];
  return (
    <>
      <PageHeading
        tab="inspect"
        detail={
          time
            ? "Last snapshot at " + time + " · " + moduleKey
            : "The whole car first. Below it, one computer at a time."
        }
      >
        <div className="row">
          <button onClick={() => onNavigate("fullscan")}>
            <Glyph name="grid" size={17} />
            Full scan
          </button>
          <button
            disabled={busy || !moduleKey}
            onClick={read}
          >
            <Glyph name="scan" size={18} />
            {busy ? "Reading…" : "Read snapshot"}
          </button>
        </div>
      </PageHeading>
      {top}
      <div className="desk-split">
        <div className="card desk-map">
          <h2>Vehicle map</h2>
          <Suspense fallback={<div className="empty">Loading vehicle…</div>}>
            <VehicleHologram
              overview
              region={active?.part?.zone ?? active?.region ?? "unknown"}
              partId={active?.part?.id ?? null}
              what={active?.part?.name ?? active?.code ?? ""}
              // Drawn again when the look-up says what kind of car it is.
              key={shape ?? "any"}
              startShape={
                shape ?? (descriptor?.includes("dpf-regen") ? "truck" : undefined)
              }
            />
          </Suspense>
        </div>
        <div className="card desk-findings">
          <div className="desk-between">
            <h2>Findings</h2>
            {codes?.data && (
              <span className="tag confirmed">
                {codes.data.confirmed_count} confirmed
              </span>
            )}
          </div>
          {codes && !codes.success && (
            <FailedResult result={codes} onEvidence={onEvidence} />
          )}
          {codes && <Warnings warnings={codes.warnings} />}
          {!codes && (
            <p className="muted">
              {busy
                ? "Reading faults…"
                : "Read a snapshot to see fault codes and their locations here."}
            </p>
          )}
          {codes?.success && !findings.length && (
            <p>No codes returned by this module.</p>
          )}
          {findings
            .filter(
              (d) =>
                d.status === "confirmed" ||
                !findings.some((x) => x.status === "confirmed"),
            )
            .slice(0, 2)
            .map((d) => (
              <button
                className="desk-line amber"
                key={d.code + d.status}
                aria-pressed={d === active}
                onClick={() => setActive(d)}
              >
                <span className="desk-icon">
                  <Glyph name={d.status === "pending" ? "alert" : "engine"} />
                </span>
                <span>
                  {d.code} · {d.status}
                  <small>
                    {d.description ??
                      d.structural_summary ??
                      "No catalog entry"}
                  </small>
                </span>
                <Glyph name="next" size={16} />
              </button>
            ))}
          <button className="desk-ask" onClick={() => onNavigate("ask")}>
            <Glyph name="spark" />
            Ask your mechanic
          </button>
          <button onClick={() => onNavigate("codes")}>
            Review all fault codes <Glyph name="next" size={16} />
          </button>
        </div>
      </div>
      {canRead && (
        <div className="card desk-snapshot">
          <div className="desk-between">
            <h2>Live snapshot</h2>
            <button onClick={() => onNavigate("live")}>
              Open live data <Glyph name="next" size={15} />
            </button>
          </div>
          {values.length ? (
            <Metrics values={values} />
          ) : (
            <small>
              {busy ? "Waiting for measurements…" : "No readings captured."}
            </small>
          )}
        </div>
      )}
      {error && <div className="banner error">{error}</div>}
    </>
  );
}
