// Live data: pick signals from what the module actually reports as supported,
// then stream them over the websocket.
//
// The picker is built from `GET /modules/{key}/signals`, which distinguishes
// "the vehicle supports this PID" from "this build can decode it". A PID with
// decoder_available: false is shown and disabled, so the gap is visible rather
// than hidden.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, describeError } from "../api/client";
import { DashboardStudio } from "./DashboardStudio";
import { Dial, Glyph, scale, instrument } from "./Instruments";
import { useLive } from "../hooks/useLive";
import type { DashTile, DecodedValue, SignalsData, SupportedPid, ToolResult } from "../api/types";
import { DashboardEditor, byTile, fractionOf, tilesFor, warningOf } from "./DashboardEditor";
import type { Sample } from "../hooks/useLive";
import { AnimatedNumber, ErrorBanner, FailedResult, Spinner, Value, Warnings, formatScalar } from "./primitives";
import { Explain, PaneIntro, useExplain } from "../explain";
import { Sparkline } from "./Sparkline";
import { saveFile, scanFilename, toCsv, whereSaved } from "./exportFile";
import { ActionMenu, Disclosure, PhoneActions, Sheet } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";

const MAX_SIGNALS = 32;

/**
 * Fallback cost of one reading, used only until the adapter reports its own.
 *
 * Deliberately not a constant the app reasons with. This number was measured on
 * one cheap ELM327 clone, and baking it in made a $10 cable the ceiling for
 * every adapter that would ever be plugged in - including the faster ones. The
 * live socket reports what the current adapter actually achieved, and that
 * replaces this the moment a first sample arrives.
 */
const ASSUMED_COST_PER_SIGNAL_MS = 75;

export function LivePane({
  moduleKey,
  answersObd2 = true,
  onEvidence,
  vin = null,
}: {
  moduleKey: string | null;
  /**
   * Whether this module answers OBD-II at all.
   *
   * Body and comfort modules do not. They implement UDS and owe service 01
   * nothing, so asking one for its supported PIDs returns nothing and the
   * picker renders empty — which reads as a broken screen rather than as a
   * question that was never going to have an answer.
   */
  answersObd2?: boolean;
  onEvidence: (ref: number) => void;
  /** The connected car's VIN: the dashboard layout is kept per car. */
  vin?: string | null;
}) {
  const [signals, setSignals] = useState<ToolResult<SignalsData> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [interval, setIntervalMs] = useState(500);
  /** Where the last export landed, or why it did not. Shown, never silent. */
  const [savedTo, setSavedTo] = useState<string | null>(null);

  const live = useLive(!!moduleKey);
  const phone = useIsPhone();
  /** Phone: the signal picker, in a sheet instead of a 280 px side column. */
  const [pickerOpen, setPickerOpen] = useState(false);
  /** Phone: the reading whose full card (explanation, provenance) is open. */
  const [detail, setDetail] = useState<string | null>(null);
  /** Phone: the "adapter cannot keep up" sentence, behind its chip. */
  const [slowOpen, setSlowOpen] = useState(false);
  /** How each reading is drawn and when it warns, by signal. The order is
   *  `selected`'s; together they are the saved layout. */
  const [tileCfg, setTileCfg] = useState<Record<string, DashTile>>({});
  const [activeLayout,setActiveLayout] = useState("Daily drive");
  const [presets,setPresets] = useState<Record<string,DashTile[]>>({});
  const loadId=useRef(0);
  const [arranging, setArranging] = useState(false);
  const [layoutSaving, setLayoutSaving] = useState(false);
  /** Set by anything the person changes, so the automatic first pick is not
   *  saved as if it were their choice. */
  const dirty = useRef(false);

  const load = useCallback(async () => {
    const request=++loadId.current;
    if (!moduleKey) return;
    // Do not ask a module a question it has no obligation to answer. The
    // request would come back empty and the empty picker would be read as a
    // fault in the app rather than as the wrong question.
    if (!answersObd2) return;
    setBusy(true);
    setError(null);
    try {
      const res = await api.signals(moduleKey);
      if(request!==loadId.current) return;
      setSignals(res);
      // Start on a handful of real gauges, not on whatever came first in the
      // mask — which is how "PIDs supported [01-20]" ended up as the opening
      // card of the dashboard.
      const gauges = (res.data?.pids ?? []).filter(
        (p) => p.decoder_available && p.signal_id && p.is_measurement !== false,
      );
      const preferred = ["engine_rpm", "vehicle_speed", "coolant_temp", "engine_load"];
      // An engine can carry one of these on a newer PID alone: a 2023 Odyssey
      // has no coolant_temp, and opened with no temperature on the dashboard.
      const has = new Set(gauges.map((p) => p.signal_id!));
      const pick = gauges
        .filter(
          (p) =>
            preferred.includes(p.signal_id!) ||
            (!!p.stands_in_for && preferred.includes(p.stands_in_for) && !has.has(p.stands_in_for)),
        )
        .sort((a,b)=>preferred.indexOf(a.stands_in_for||a.signal_id!)-preferred.indexOf(b.stands_in_for||b.signal_id!))
        .map((p) => p.signal_id!);
      // The layout saved for this car wins over the automatic pick. A signal
      // in it that this module does not offer is skipped, not an error: the
      // same car read through another module, or a profile that changed.
      const saved = await api.dashboard(vin);
      if(request!==loadId.current) return;
      setActiveLayout(saved?.active||"Daily drive");
      setPresets(saved?.presets??{});
      const offered = new Set(gauges.map((p) => p.signal_id!));
      const kept = (saved?.tiles ?? []).filter((t) => offered.has(t.signal));
      dirty.current = false;
      if (kept.length) {
        setTileCfg(byTile(kept));
        setSelected(kept.map((t) => t.signal));
      } else {
        setTileCfg({});
        setSelected(pick.length ? pick : gauges.slice(0, 4).map((p) => p.signal_id!));
      }
    } catch (e) {
      if (request!==loadId.current) return;
      setError(describeError(e));
      setSignals(null);
    } finally {
      if (request===loadId.current) setBusy(false);
    }
  }, [moduleKey, answersObd2, vin]);

  // Changing module must stop the stream. The socket is per-connection, not
  // per-module, so a subscription left running would keep sampling the module
  // the user just navigated away from while the page describes a different one.
  useEffect(() => {
    dirty.current=false;
    setArranging(false);
    setBusy(false);
    setSignals(null);
    setSelected([]);
    setDetail(null);
    live.unsubscribe();
    void load();
    // `live.unsubscribe` is stable; re-running this when it changes identity
    // would cancel the stream the user just started.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [load]);

  const decodable = useMemo(
    () => (signals?.data?.pids ?? []).filter((p) => p.decoder_available && p.signal_id),
    [signals],
  );
  const undecodable = useMemo(
    () => (signals?.data?.pids ?? []).filter((p) => !p.decoder_available),
    [signals],
  );

  const streaming = !!live.subscribed;
  const minInterval = live.limits?.min_interval_ms ?? 50;
  const maxSignals = live.limits?.max_signals ?? MAX_SIGNALS;
  const { easy } = useExplain();

  const tiles = useMemo(() => tilesFor(selected, tileCfg), [selected, tileCfg]);
  const tileOf = (id: string) => tiles.find((t) => t.signal === id);

  // Save what the person arranged, a moment after they stop changing it.
  useEffect(() => {
    if (!dirty.current || arranging) return;
    const timer = setTimeout(() => {
      setLayoutSaving(true);
      api.saveDashboard(vin, tiles)
        .catch((e) => setError(describeError(e)))
        .finally(() => setLayoutSaving(false));
    }, 800);
    return () => clearTimeout(timer);
  }, [tiles, vin, arranging]);

  function arrange(next: DashTile[]) {
    dirty.current = true;
    setTileCfg((cfg) => ({ ...cfg, ...byTile(next) }));
    setSelected(next.map((t) => t.signal));
  }

  /** The streamed signals in the order the person arranged them. */
  function ordered(ids: string[]): string[] {
    const rank = (id: string) => {
      const i = selected.indexOf(id);
      return i < 0 ? Number.MAX_SAFE_INTEGER : i;
    };
    return [...ids].sort((a, b) => rank(a) - rank(b));
  }

  function toggle(signalId: string) {
    dirty.current = true;
    setSelected((s) =>
      s.includes(signalId) ? s.filter((x) => x !== signalId)
        : s.length >= maxSignals ? s
        : [...s, signalId],
    );
  }

  /**
   * The signals that are actually gauges.
   *
   * "Supported PIDs [01-20]" is a list of which questions the car will answer.
   * "Monitor status" is a set of flags. Both are real and worth reading — they
   * are on the Inspect screen, where they mean something — but neither belongs
   * on a strip chart, and selecting All used to put four of them there.
   */
  const measurements = useMemo(
    () => decodable.filter((p) => p.is_measurement !== false),
    [decodable],
  );
  const notGauges = useMemo(
    () => decodable.filter((p) => p.is_measurement === false),
    [decodable],
  );

  /**
   * Select everything worth watching, within what the adapter can keep up with.
   *
   * Two caps, and the tighter one wins. The socket's own limit is a hard
   * maximum. The softer one is arithmetic: an ELM327 needs roughly 60-80 ms per
   * PID, so asking for thirty of them on a 100 ms interval guarantees every
   * sample arrives incomplete. That is exactly what happened — 32 signals, a
   * 2286 ms round trip, and a dashboard that blinked.
   */
  function selectAll() {
    dirty.current = true;
    setSelected(measurements.slice(0, affordable).map((p) => p.signal_id!));
  }

  /**
   * How many readings this interval can realistically carry on THIS adapter.
   *
   * Measured, not assumed. The socket reports how long the last round trip
   * actually took for a known number of signals, which gives a real per-signal
   * cost for whatever hardware is plugged in right now. A faster adapter earns
   * a bigger set immediately, with no constant to edit.
   */
  const measuredCost =
    live.latest?.execution_time_ms && live.subscribed?.signals.length
      ? live.latest.execution_time_ms / live.subscribed.signals.length
      : null;
  const costPerSignal = measuredCost ?? ASSUMED_COST_PER_SIGNAL_MS;
  const affordable = Math.max(3, Math.min(maxSignals, Math.floor(interval / costPerSignal)));
  const allSelected =
    measurements.length > 0 && selected.length >= Math.min(measurements.length, affordable);
  const overCap = measurements.length > affordable;

  function start() {
    if (moduleKey && selected.length) live.subscribe(moduleKey, selected, interval);
  }

  // Every sample still in the buffer, not just the one on screen. A strip
  // chart you cannot take away with you is a strip chart you have to sit and
  // watch.
  function exportCsv() {
    void saveFile(
      scanFilename("live", null, "csv"),
      toCsv(
        ["time", "signal", "value", "unit", "verification"],
        live.history.flatMap((s) =>
          Object.entries(s.values).map(([id, v]) => [
            new Date(s.at).toISOString(),
            id,
            v.value.type === "number" || v.value.type === "integer"
              ? v.value.value
              : JSON.stringify(v.value),
            v.unit ?? "",
            v.provenance.verification,
          ]),
        ),
      ),
    )
      .then((r) => setSavedTo(whereSaved(r)))
      .catch((e) => setSavedTo(`could not save: ${describeError(e).message}`));
  }

  const intervalSelect = (
    <select
      id="interval"
      className="live-interval"
      aria-label={easy ? "Refresh every" : "Sample interval"}
      value={interval}
      onChange={(e) => setIntervalMs(Number(e.target.value))}
      disabled={streaming}
    >
      {[100, 250, 500, 1000, 2000].map((ms) => (
        <option key={ms} value={ms} disabled={ms < minInterval}>{ms} ms</option>
      ))}
    </select>
  );
  const roundTrip = live.latest?.execution_time_ms ?? null;
  const behind = !!live.subscribed && roundTrip != null && roundTrip > live.subscribed.interval_ms;

  if (!moduleKey) return <div className="empty">Select a module.</div>;

  // Said rather than shown as an empty list. This module is working perfectly
  // and simply does not answer this kind of question, which is a different
  // thing from a module that failed to respond — and the screen has to be the
  // one that makes the difference clear.
  if (!answersObd2) {
    return (
      <div className="pane">
        {(!phone || !streaming) && <PaneIntro kind="concept" id="live_data" />}
        <div className="card">
          <strong>This computer does not report live sensor data.</strong>
          <p className="muted" style={{ marginBottom: 8 }}>
            {moduleKey} is a body or comfort module — doors, seats, lighting, the dash. Live
            data is an emissions feature, and these modules are not emissions modules. They
            answer a different language entirely, so there is nothing here to graph.
          </p>
          <p className="faint" style={{ margin: 0, fontSize: 12 }}>
            It is not broken and it is not switched off. What these modules <em>do</em> hold is
            configuration — look under <strong>Settings on the car</strong> — and they can
            still report fault codes.
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="pane">
      {(!phone || !streaming) && <PaneIntro kind="concept" id="live_data" />}

      {phone ? (
        // Phone: one line. Start/Stop and the interval sit in the action bar at
        // the bottom where a thumb reaches them; reloading and exporting are
        // occasional, so they go behind More.
        <div className="live-phone-head">
          <div className="live-phone-title">
            <strong>{streaming?activeLayout:"Live data"}</strong>
            {!streaming && signals?.data && (
              <span className="faint">
                {easy
                  ? `${decodable.length} available`
                  : `${signals.data.count} PIDs, ${decodable.length} decodable`}
              </span>
            )}
          </div>
          <ActionMenu
            items={[
              {
                label: easy ? "Refresh the list" : "Reload PIDs",
                detail: "Ask the module again which readings it supports.",
                onSelect: () => void load(),
                disabled: busy,
              },
              {
                label: "Arrange the dashboard",
                detail: "Order, style, warning limits, and what shows on the car screen. Saved for this car.",
                onSelect: () => setArranging(true),
                disabled: !selected.length || streaming || layoutSaving,
              },
              {
                label: "Export as a spreadsheet",
                detail: live.history.length
                  ? "Save every reading captured so far as a CSV file."
                  : "Nothing captured yet. Start a stream first.",
                onSelect: exportCsv,
                disabled: !live.history.length,
              },
            ]}
          />
        </div>
      ) : (
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 12 }}>
        <div className="row">
          <strong>Live data</strong>
          {!easy && <span className="faint mono">{moduleKey}</span>}
          {signals?.data && (
            <span className="faint">
              {easy
                ? `${decodable.length} readings available`
                : `${signals.data.count} supported PIDs, ${decodable.length} decodable`}
            </span>
          )}
        </div>
        <div className="row">
          <label className="faint" htmlFor="interval">
            {easy ? "refresh" : "interval"}
          </label>
          {intervalSelect}
          {streaming ? (
            <button className="danger" onClick={live.unsubscribe}>Stop</button>
          ) : (
            <button className="primary" onClick={start} disabled={!selected.length || live.socket !== "open"}>
              Start
            </button>
          )}
          <button onClick={() => void load()} disabled={busy}>
            {busy ? <Spinner /> : easy ? "Refresh list" : "Reload PIDs"}
          </button>
          <button
            onClick={() => setArranging((a) => !a)}
            disabled={!selected.length}
            title="Order, style, warning limits, and what shows on the car screen. Saved for this car."
          >
            Arrange
          </button>
          {/* Every sample still in the buffer; see exportCsv. */}
          <button
            disabled={!live.history.length}
            title="Save every reading captured so far as a spreadsheet."
            onClick={exportCsv}
          >
            Export
          </button>
        </div>
      </div>
      )}

      {savedTo && (
        <div className="banner info">
          <span className="b-code">saved</span>
          <span className="mono" style={{ fontSize: 12, wordBreak: "break-all" }}>{savedTo}</span>
        </div>
      )}
      <ErrorBanner error={error} />
      {signals && !signals.success && <FailedResult result={signals} onEvidence={onEvidence} />}
      {signals && <Warnings warnings={signals.warnings} />}
      {live.error && (
        <div className="banner error">
          <span className="b-code">{live.error.code}</span>
          <span>{live.error.message}</span>
        </div>
      )}
      <Warnings warnings={live.warnings} />

      {live.subscribed && phone && (
        <>
          <div className="live-status">
            <span className="pill"><span className="dot ready" />streaming</span>
            <span className="live-status-what">
              {live.subscribed.signals.length} · every {live.subscribed.interval_ms} ms
              {live.subscribed.interval_ms !== interval && ` (asked ${interval})`}
            </span>
            {roundTrip != null && (
              behind ? (
                <button
                  className="live-slow-chip"
                  aria-expanded={slowOpen}
                  onClick={() => setSlowOpen((o) => !o)}
                >
                  behind ⓘ
                </button>
              ) : (
                <span className="faint live-status-rt">{roundTrip} ms trip</span>
              )
            )}
          </div>
          {behind && slowOpen && (
            <div className="hint-text" role="note">
              The last round trip took {roundTrip} ms, longer than the{" "}
              {live.subscribed.interval_ms} ms interval: the adapter cannot keep up with this
              set. Drop a signal or slow down.
            </div>
          )}
        </>
      )}
      {live.subscribed && !phone && (
        <div className="row faint" style={{ marginBottom: 10 }}>
          <span className="pill"><span className="dot ready" />streaming</span>
          <span>
            sampling {live.subscribed.signals.length} signal
            {live.subscribed.signals.length === 1 ? "" : "s"} every{" "}
            <strong>{live.subscribed.interval_ms} ms</strong>
            {live.subscribed.interval_ms !== interval && ` (clamped from ${interval} ms)`}
          </span>
          {live.latest?.execution_time_ms != null && (
            <span className={live.latest.execution_time_ms > live.subscribed.interval_ms ? "" : "faint"}>
              last round trip {live.latest.execution_time_ms} ms
              {live.latest.execution_time_ms > live.subscribed.interval_ms &&
                " - the adapter cannot keep up with this set; drop a signal or slow down"}
            </span>
          )}
        </div>
      )}

      {arranging && !phone && (
        <div className="section">
          <h2>Arrange the dashboard</h2>
          <DashboardEditor
            tiles={tiles}
            nameOf={(id) => friendlyName(id, decodable)}
            onChange={arrange}
            onDone={() => setArranging(false)}
            saving={layoutSaving}
          />
        </div>
      )}

      <div className="live-layout">
        <div>
          {phone && !streaming && (
            // The picker is a sheet on a phone. This row says what is chosen
            // and opens it; the dashboard keeps the whole width.
            <>
            <button className="open-studio" disabled={!measurements.length || layoutSaving || busy} onClick={()=>setArranging(true)}>
              <Glyph name="grid"/><span>{activeLayout}<small>Edit dashboard · Android Auto</small></span><Glyph name="next"/>
            </button>
            <button className="live-choose" onClick={() => setPickerOpen(true)}>
              <span>
                {easy ? "Choose what to watch" : "Choose signals"} ({selected.length})
              </span>
              <span className="faint live-choose-sub">
                {streaming ? "stop to change" : `up to ${affordable} at ${interval} ms`}
              </span>
            </button>
            </>
          )}
          {live.latest && phone ? (
            <>
              <div className="live-tiles">
                {ordered(live.subscribed?.signals ?? []).map((id) => {
                  // The last value ever seen, not only this sample's: see the
                  // desktop branch below for why a sample is a subset.
                  const v = live.latest!.values[id] ?? lastSeen(live.history, id);
                  const fresh = !!live.latest!.values[id];
                  return (
                    <LiveTile
                      key={id}
                      name={v?.name ?? friendlyName(id, decodable)}
                      value={v}
                      fresh={fresh}
                      series={seriesOf(live.history, id)}
                      tile={tileOf(id)}
                      onOpen={() => setDetail(id)}
                    />
                  );
                })}
              </div>
              <div className="faint live-tiles-note">
                Tap a reading for what it means and where the number came from.
              </div>
            </>
          ) : live.latest ? (
            <div className="grid-2">
              {ordered(live.subscribed?.signals ?? []).map((id) => {
                // The last value we ever saw, not just the one in this sample.
                //
                // At 32 signals the adapter cannot answer them all inside one
                // interval, so each sample returns a different subset and every
                // card blanked to "not returned in the last sample" and back
                // again. That is the flicker: the data was fine, the rendering
                // threw it away. A reading that is two seconds old is still a
                // reading — it just has to say so.
                const v = live.latest!.values[id] ?? lastSeen(live.history, id);
                const fresh = !!live.latest!.values[id];
                if (!v) {
                  return (
                    <div className="card muted" key={id}>
                      <div style={{ fontWeight: 500 }}>{friendlyName(id, decodable)}</div>
                      <div className="faint" style={{ fontSize: 12, marginTop: 4 }}>
                        waiting for the first reading
                      </div>
                    </div>
                  );
                }
                const series = live.history
                  .map((s) => {
                    const val = s.values[id]?.value;
                    return val && (val.type === "number" || val.type === "integer")
                      ? { at: s.at, y: val.value }
                      : null;
                  })
                  .filter((p): p is { at: number; y: number } => p !== null);
                const tile = tileOf(id);
                const warn = warningOf(tile, v);
                const fraction = tile?.style === "bar" ? fractionOf(tile, v) : null;
                return (
                  <div key={id} className={`dash-card${tile?.size === "wide" ? " dash-wide" : ""}${warn ? " dash-warn" : ""}`}>
                    <Value value={v} onEvidence={onEvidence} animate={fresh} stale={!fresh} compact />
                    {warn && <span className="tag confirmed dash-warn-tag">{warn}</span>}
                    {fraction != null && <DashBar fraction={fraction} warn={!!warn} />}
                    {(tile?.style ?? "spark") === "spark" && series.length > 1 && <Sparkline points={series} unit={v.unit} />}
                  </div>
                );
              })}
            </div>
          ) : (
            <div className="empty">
              {streaming ? <Spinner label="Waiting for the first sample" />
                : selected.length ? (phone ? "Tap Start." : "Press Start.")
                : "Choose at least one signal."}
              {/* Why Start is greyed out, on the phone where no tooltip can say. */}
              {phone && !streaming && live.socket !== "open" && (
                <div className="faint live-socket">
                  {live.socket === "connecting"
                    ? "Opening the live connection…"
                    : "The live connection is closed."}
                </div>
              )}
            </div>
          )}
        </div>

        {!phone && (
        <div>
          <div className="section">
            <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
              <h2 style={{ margin: 0 }}>
                {easy ? "What to watch" : "Signals"} ({selected.length}/{affordable})
              </h2>
              <div className="row" style={{ gap: 4 }}>
                <button
                  className="mini"
                  onClick={selectAll}
                  disabled={streaming || allSelected || !measurements.length}
                  title={
                    overCap
                      ? `At ${interval} ms the adapter can carry about ${affordable} readings. ` +
                        `Selecting more than that guarantees every sample arrives incomplete.`
                      : "Watch every reading this car offers."
                  }
                >
                  All{overCap ? ` (${affordable})` : ""}
                </button>
                <button
                  className="mini"
                  onClick={() => { dirty.current = true; setSelected([]); }}
                  disabled={streaming || !selected.length}
                >
                  None
                </button>
              </div>
            </div>
            <Explain kind="concept" id="live_data" />
            <div className="checks">
              {measurements.map((p) => (
                <PidCheck
                  key={p.pid}
                  pid={p}
                  checked={selected.includes(p.signal_id!)}
                  disabled={streaming}
                  onToggle={() => toggle(p.signal_id!)}
                />
              ))}
              {!measurements.length && !busy && (
                <span className="faint">This module reported nothing this build can read.</span>
              )}
            </div>
          </div>

          {/* Real readings, deliberately not offered as gauges. Listed rather
              than hidden: a person who ticked "Monitor status" last time and
              cannot find it now deserves to know where it went, and where it
              actually lives. */}
          {notGauges.length > 0 && (
            <div className="section">
              <h2>{easy ? "Not gauges" : "Status, not measurements"} ({notGauges.length})</h2>
              <div className="explain">
                These are lists and flags rather than numbers, so they do not plot on a
                graph. You can see them on the Inspect screen, where they are read once and
                explained properly.
              </div>
              <div className="faint" style={{ fontSize: 12, lineHeight: 1.8, marginTop: 6 }}>
                {notGauges.map((p) => p.name ?? p.signal_id).join(" · ")}
              </div>
            </div>
          )}

          {undecodable.length > 0 && (
            <div className="section">
              <h2>
                {easy ? "Offered, but we can't read these" : "Supported, not decodable"} (
                {undecodable.length})
              </h2>
              <Explain kind="concept" id="supported_not_decodable" />
              {/* Shown as bare identifiers on purpose: naming them would mean
                  guessing what they measure, which is the one thing this
                  project will not do. The list is the honest form of "we do
                  not know yet". */}
              <div className="mono faint" style={{ fontSize: 11, lineHeight: 1.7, marginTop: 6 }}>
                {undecodable.map((p) => p.hex).join("  ")}
              </div>
            </div>
          )}
        </div>
        )}
      </div>

      {phone && (
        <Sheet
          open={pickerOpen}
          onClose={() => setPickerOpen(false)}
          tall
          title={`${easy ? "What to watch" : "Signals"} (${selected.length}/${affordable})`}
          footer={
            <button className="primary" onClick={() => setPickerOpen(false)}>
              Done
            </button>
          }
        >
          {streaming && (
            <div className="banner info">
              <span className="b-code">streaming</span>
              <span>Stop the stream to change what is watched.</span>
            </div>
          )}
          <div className="live-bulk">
            <button
              onClick={selectAll}
              disabled={streaming || allSelected || !measurements.length}
            >
              All ({Math.min(measurements.length, affordable)})
            </button>
            <button onClick={() => { dirty.current = true; setSelected([]); }} disabled={streaming || !selected.length}>
              None
            </button>
          </div>
          {/* The reason for the cap, said rather than hidden in a tooltip a
              touch screen never shows. */}
          {overCap && (
            <div className="faint live-cap">
              At {interval} ms this adapter carries about {affordable}; more and every sample
              arrives incomplete.
            </div>
          )}
          <div className="live-pick-list">
            {measurements.map((p) => (
              <PidRow
                key={p.pid}
                pid={p}
                checked={selected.includes(p.signal_id!)}
                disabled={
                  streaming || (!selected.includes(p.signal_id!) && selected.length >= maxSignals)
                }
                onToggle={() => toggle(p.signal_id!)}
              />
            ))}
            {!measurements.length && !busy && (
              <span className="faint">This module reported nothing this build can read.</span>
            )}
            {busy && <Spinner label="Asking the module what it supports" />}
          </div>

          <Disclosure summary={easy ? "What is live data?" : "About live data"}>
            <Explain kind="concept" id="live_data" />
          </Disclosure>
          {/* Listed rather than hidden, as on desktop: someone who ticked
              "Monitor status" last time deserves to know where it went. */}
          {notGauges.length > 0 && (
            <Disclosure
              summary={`${easy ? "Not gauges" : "Status, not measurements"} (${notGauges.length})`}
            >
              <div className="explain">
                These are lists and flags rather than numbers, so they do not plot on a graph.
                You can see them on the Check screen, where they are read once and explained
                properly.
              </div>
              <div className="faint live-small-list">
                {notGauges.map((p) => p.name ?? p.signal_id).join(" · ")}
              </div>
            </Disclosure>
          )}
          {undecodable.length > 0 && (
            <Disclosure
              summary={`${easy ? "Offered, but we can't read these" : "Supported, not decodable"} (${undecodable.length})`}
            >
              <Explain kind="concept" id="supported_not_decodable" />
              {/* Bare identifiers on purpose: naming them would be guessing. */}
              <div className="mono faint live-small-list">
                {undecodable.map((p) => p.hex).join("  ")}
              </div>
            </Disclosure>
          )}
        </Sheet>
      )}

      {phone && (
        <Sheet open={arranging} onClose={() => setArranging(false)} tall title="Arrange the dashboard">
          <DashboardStudio tiles={tiles} signals={measurements} latest={live.latest?.values}
            active={activeLayout} presets={presets}
            save={async (name,next,book)=>{
              const request=loadId.current;
              await api.saveDashboard(vin,next,name,book);
              if(request!==loadId.current)return;
              dirty.current=false;
              setActiveLayout(name);
              setPresets(book);
              setTileCfg(byTile(next));
              setSelected(next.map(t=>t.signal));
              setArranging(false);
            }}/>
        </Sheet>
      )}

      {phone && (() => {
        // Read live, so the open card keeps moving with the stream.
        const v = detail
          ? (live.latest?.values[detail] ?? lastSeen(live.history, detail))
          : null;
        const fresh = !!(detail && live.latest?.values[detail]);
        const series = detail ? seriesOf(live.history, detail) : [];
        return (
          <Sheet
            open={!!detail}
            onClose={() => setDetail(null)}
            title={detail ? (v?.name ?? friendlyName(detail, decodable)) : ""}
          >
            {v ? (
              <>
                <Value
                  value={v}
                  onEvidence={(ref) => { setDetail(null); onEvidence(ref); }}
                  animate={fresh}
                  stale={!fresh}
                />
                {series.length > 1 && <Sparkline points={series} unit={v.unit} />}
              </>
            ) : (
              <div className="empty">No reading yet.</div>
            )}
          </Sheet>
        );
      })()}

      <PhoneActions>
        {intervalSelect}
        {streaming ? (
          <button className="primary" onClick={live.unsubscribe}>Stop</button>
        ) : (
          <button
            className="primary"
            onClick={start}
            disabled={!selected.length || live.socket !== "open"}
          >
            Start
          </button>
        )}
      </PhoneActions>
    </div>
  );
}

function PidCheck({
  pid,
  checked,
  disabled,
  onToggle,
}: {
  pid: SupportedPid;
  checked: boolean;
  disabled: boolean;
  onToggle: () => void;
}) {
  const unverified = pid.verification && pid.verification !== "verified";
  const { easy, text } = useExplain();
  const explanation = pid.signal_id ? text("signal", pid.signal_id) : null;
  return (
    <label
      className={`check${disabled ? " disabled" : ""}`}
      // The full explanation on hover, at whichever level is selected. This is
      // the cheapest place to answer "what even is this?" without the picker
      // turning into a wall of prose.
      title={explanation ?? undefined}
    >
      <input type="checkbox" checked={checked} disabled={disabled} onChange={onToggle} />
      <span style={{ flex: 1, minWidth: 0 }}>
        <span style={{ display: "block", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
          {pid.name ?? pid.signal_id}
        </span>
        <span className="mono faint" style={{ fontSize: 11 }}>
          {easy
            ? (pid.unit ?? "")
            : `${pid.hex} ${pid.signal_id}${pid.unit ? ` (${pid.unit})` : ""}`}
        </span>
      </span>
      {unverified && <span className="tag unverified">{easy ? "unchecked" : "unver"}</span>}
    </label>
  );
}

/**
 * One signal in the phone picker: a whole row to tap, with the explanation the
 * desktop puts in a hover tooltip written out underneath, since a finger never
 * hovers.
 */
function PidRow({
  pid,
  checked,
  disabled,
  onToggle,
}: {
  pid: SupportedPid;
  checked: boolean;
  disabled: boolean;
  onToggle: () => void;
}) {
  const unverified = pid.verification && pid.verification !== "verified";
  const { easy, text } = useExplain();
  const explanation = pid.signal_id ? text("signal", pid.signal_id) : null;
  const ident = easy
    ? (pid.unit ?? "")
    : `${pid.hex} ${pid.signal_id}${pid.unit ? ` (${pid.unit})` : ""}`;
  return (
    <label className={`live-pick-row${disabled ? " disabled" : ""}${checked ? " checked" : ""}`}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={onToggle} />
      <span className="live-pick-main">
        <span className="live-pick-name">
          {pid.name ?? pid.signal_id}
          {unverified && <span className="tag unverified">{easy ? "unchecked" : "unverified"}</span>}
        </span>
        {explanation && <span className="live-pick-why">{explanation}</span>}
        {ident && <span className="mono faint live-pick-id">{ident}</span>}
      </span>
    </label>
  );
}

/**
 * A reading on the phone dashboard: the name, the number large enough to read
 * at arm's length, its unit, and which way it is going.
 *
 * The full card - what the reading means, the unverified and out-of-range
 * banners in words, the decoder and the evidence link - is one tap away in a
 * sheet. What may not wait for that tap stays on the tile as a tag: a reading
 * that is unverified, suspect, or carried over from an earlier sample says so
 * here, because a big number with no qualifier reads as a measurement.
 */
function LiveTile({
  name,
  value,
  fresh,
  series,
  tile,
  onOpen,
}: {
  name: string;
  value: DecodedValue | null;
  fresh: boolean;
  series: { at: number; y: number }[];
  /** How the owner arranged it; absent means the default, a number and trend. */
  tile?: DashTile;
  onOpen: () => void;
}) {
  const { easy } = useExplain();
  const wide = tile?.size === "wide" ? " dash-wide" : "";
  if (!value) {
    return (
      <div className={`live-tile live-tile-waiting${wide}`}>
        <span className="live-tile-name">{name}</span>
        <span className="faint live-tile-sub">waiting for the first reading</span>
      </div>
    );
  }
  const numeric = value.value.type === "number" || value.value.type === "integer";
  const unverified = value.provenance.verification !== "verified";
  const units=scale(value.unit,tile?.us);
  const raw = numeric ? (value.value as { value: number }).value : 0;
  const n = units.show(raw);
  const warn = warningOf(tile, value);
  const style = tile?.style ?? "spark";
  const fraction = style === "bar" ? fractionOf(tile, value) : null;
  return (
    <div
      style={{"--instrument-color":warn?"#ff7773":tile?.color||instrument(tile?.signal??"")[1]} as React.CSSProperties}
      className={`live-tile${value.out_of_range ? " live-tile-suspect" : ""}${warn ? " dash-warn" : ""}${wide}`}
      role="button"
      tabIndex={0}
      onClick={onOpen}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onOpen();
        }
      }}
    >
      <span className="live-tile-name">{name}</span>
      {numeric && style==="dial" && tile && <Dial tile={tile} warn={!!warn}
        fraction={instrument(tile.signal)[2] ? raw/instrument(tile.signal)[2]! : fractionOf(tile,value)}/>}
      {numeric ? (
        <span className={`live-tile-value${fresh ? "" : " value-stale"}${value.out_of_range ? " value-suspect" : ""}`}>
          <span className="live-tile-num">
            {fresh ? (
              <AnimatedNumber
                value={n}
                format={(x) => (Number.isInteger(n) ? String(Math.round(x)) : x.toFixed(2))}
              />
            ) : (
              String(n)
            )}
          </span>
          {value.unit && <span className="live-tile-unit">{units.label}</span>}
        </span>
      ) : (
        <span className={`value-text live-tile-text${fresh ? "" : " value-stale"}`}>
          {formatScalar(value.value)}
          {value.unit ? ` ${value.unit}` : ""}
        </span>
      )}
      {(unverified || value.out_of_range || !fresh || warn) && (
        <span className="live-tile-tags">
          {warn && <span className="tag confirmed">{warn}</span>}
          {unverified && <span className="tag unverified">{easy ? "unchecked" : "unverified"}</span>}
          {value.out_of_range && <span className="tag confirmed">suspect</span>}
          {!fresh && <span className="tag">earlier sample</span>}
        </span>
      )}
      {fraction != null && <DashBar fraction={fraction} warn={!!warn} />}
      {style === "spark" && series.length > 1 && <Sparkline points={tile?.us?series.map(p=>({...p,y:units.show(p.y)})):series} unit={units.label} height={40} compact />}
    </div>
  );
}

/** The bar style: where the reading sits between its limits. */
function DashBar({ fraction, warn }: { fraction: number; warn: boolean }) {
  return (
    <span className={`dash-bar${warn ? " warn" : ""}`} aria-hidden="true">
      <span style={{ width: `${Math.round(fraction * 100)}%` }} />
    </span>
  );
}

/** A signal's numeric history, for its trend line. */
function seriesOf(history: Sample[], id: string): { at: number; y: number }[] {
  const out: { at: number; y: number }[] = [];
  for (const s of history) {
    const val = s.values[id]?.value;
    if (val && (val.type === "number" || val.type === "integer")) out.push({ at: s.at, y: val.value });
  }
  return out;
}

/**
 * The most recent value for a signal anywhere in the history buffer.
 *
 * Needed because a sample is not a snapshot of everything. The adapter answers
 * what it can inside the interval, so any given sample carries a subset, and
 * reading only the latest one makes two thirds of the dashboard blink.
 */
function lastSeen(history: Sample[], id: string): DecodedValue | null {
  for (let i = history.length - 1; i >= 0; i--) {
    const v = history[i].values[id];
    if (v) return v;
  }
  return null;
}

/** A signal's human name, falling back to its id when the list has not loaded. */
function friendlyName(id: string, decodable: SupportedPid[]): string {
  return decodable.find((p) => p.signal_id === id)?.name ?? id;
}
