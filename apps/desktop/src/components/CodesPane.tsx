import {PageHeading} from "./shell/DesktopShell";
import {Metrics} from "./DesktopInspection";
// Trouble codes for the selected module.
//
// Two contract rules shape this pane:
//  * the same code can appear twice with different statuses (confirmed and
//    permanent are two distinct observations), so rows are keyed by
//    (code, status) and never collapsed by code alone.
//  * `description` is null when the code is not in the catalog. That is the
//    answer. Nothing is synthesised client-side to fill the gap.

import { useCallback, useEffect, useState } from "react";
import { api, describeError } from "../api/client";
import type { ClearResult, Dtc, DtcData, FreezeFrameData, ToolResult } from "../api/types";
import { WhereItIs, isPlaced } from "./WhereItIs";
import { ErrorBanner, FailedResult, Spinner, Value, Warnings } from "./primitives";
import { PaneIntro, useExplain } from "../explain";
import { saveFile, scanFilename, toCsv, whereSaved } from "./exportFile";
import { Glyph } from "./Instruments";
import { ClearCodesDialog } from "./ClearCodesDialog";
import { mechanicPrompt } from "./mechanicPrompt";
import { ActionMenu, PhoneActions } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";

export function CodesPane({
  fromCar,onCount,
  onWholeCar,
  computers,
  moduleKey,
  onEvidence,
  onAskMechanic,
  vehicle,
}: {
  onCount:(n:number)=>void;
  /** Open the list of every computer. */
  onWholeCar?: () => void;
  /** How many computers this car is known to have. */
  computers?: number;
  fromCar?: boolean;
  moduleKey: string | null;
  onEvidence: (ref: number) => void;
  /** Open Ask and send this as the person's first message. */
  onAskMechanic?: (prompt: string) => void;
  /** How the car is named on screen, for the message. */
  vehicle?: string | null;
}) {
  const [result, setResult] = useState<ToolResult<DtcData> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [frame, setFrame] = useState<ToolResult<FreezeFrameData> | null>(null);
  const [frameBusy, setFrameBusy] = useState(false);
  /** Where the last export landed, or why it did not. Shown, never silent. */
  const [savedTo, setSavedTo] = useState<string | null>(null);

  const read = useCallback(async () => {
    if (!moduleKey) return;
    setBusy(true);
    setError(null);
    setFrame(null);
    try {
      setResult(await api.dtcs(moduleKey));
    } catch (e) {
      setError(describeError(e));
      setResult(null);
    } finally {
      setBusy(false);
    }
  }, [moduleKey]);

  useEffect(() => {
    setResult(null);
    setFrame(null);
    void read();
  }, [read]);

  async function readFreezeFrame() {
    if (!moduleKey) return;
    setFrameBusy(true);
    try {
      setFrame(await api.freezeFrame(moduleKey, 0));
    } catch (e) {
      setError(describeError(e));
    } finally {
      setFrameBusy(false);
    }
  }

  const { easy } = useExplain();
  const [clearing, setClearing] = useState(!!fromCar);
  const [cleared, setCleared] = useState<ToolResult<ClearResult> | null>(null);
  const phone = useIsPhone();
  const [index,setIndex]=useState(0);
  useEffect(()=>{
    setIndex(0);
    if(result?.success&&result.data)onCount(new Set(result.data.dtcs.map(d=>d.code)).size);
  },[result,onCount]);
  if (!moduleKey) return <div className="empty">Select a module.</div>;

  const dtcs = result?.data?.dtcs ?? [];
  const frameValues=frame?.values??[];
  const common=frameValues.filter(v=>["engine_rpm","vehicle_speed","coolant_temp","engine_load"].includes(v.signal_id));
  const selected=dtcs[index]??dtcs[0];
  const ask = onAskMechanic
    ? (codes: Dtc[]) => onAskMechanic(mechanicPrompt(codes, { vehicle, frame }))
    : undefined;

  function exportCodes() {
    void saveFile(
      scanFilename("codes", null, "csv"),
      toCsv(
        ["code", "status", "module", "description", "source", "structural"],
        dtcs.map((d) => [
          d.code,
          d.status,
          d.module,
          d.description ?? "",
          d.verification ?? "",
          d.structural_summary ?? "",
        ]),
      ),
    ).then((r) => setSavedTo(whereSaved(r))).catch(() => setSavedTo("could not save"));
  }

  return (
    <div className="pane">
      {phone&&<PaneIntro kind="concept" id="dtc" />}
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 12 }}>
        {!phone?<PageHeading tab="codes" detail={moduleKey+"  /  "+new Set(dtcs.map(d=>d.code)).size+" distinct codes · "+dtcs.length+" records"}/>:<div className="row">
          <strong>Trouble codes</strong>
          {!easy && <span className="faint mono">{moduleKey}</span>}
        </div>}
        {/* On a phone the one main action, Re-read, is pinned at the bottom
            and the rest go in a menu, with Clear last and marked. */}
        {phone ? (
          <ActionMenu
            items={[
              {
                label: frameBusy ? "Reading freeze frame…" : "Read freeze frame",
                detail: "The snapshot the engine saved when a fault was recorded.",
                onSelect: () => void readFreezeFrame(),
                disabled: frameBusy || !result?.success,
              },
              {
                label: "Export",
                detail: "The codes as a spreadsheet file.",
                onSelect: exportCodes,
                disabled: !dtcs.length,
              },
              {
                label: "Clear codes",
                detail: "Erase stored codes, freeze frames and self-test results. Cannot be undone.",
                onSelect: () => setClearing(true),
                disabled: busy || !result?.success,
                danger: true,
              },
            ]}
          />
        ) : (
        <div className="row">
          {!dtcs.length&&<button onClick={readFreezeFrame} disabled={frameBusy||!result?.success}>Read freeze frame</button>}
          <button className="primary" onClick={() => void read()} disabled={busy}>
            {busy ? <Spinner label="Reading" /> : "Re-read"}
          </button>
          <button
            disabled={!dtcs.length}
            onClick={exportCodes}
          >
            <Glyph name="download" size={16}/> Export
          </button>
          {/* Deliberately last and styled as destructive. It is the one thing
              on this screen that changes the vehicle. */}
          <button
            className="danger"
            onClick={() => setClearing(true)}
            disabled={busy || !result?.success}
            title="Erase stored codes, freeze frames and self-test results. Cannot be undone."
          >
            <Glyph name="trash" size={16}/> Clear codes
          </button>
        </div>
        )}
      </div>

      {cleared && (() => {
        // Only a module that said its codes are gone counts as cleared. One
        // that accepted and had not finished is not, yet.
        const erased = !!cleared.success && !!cleared.data?.cleared_by.length;
        const label = !cleared.success ? "not cleared" : erased ? "cleared" : "not confirmed";
        return (
          <div className={`banner ${!cleared.success ? "serious" : erased ? "info" : "caution"}`}>
            <span className="b-code">{label}</span>
            <div>
              {!cleared.success ? (
                <>{cleared.error?.message ?? "The vehicle refused."}</>
              ) : erased ? (
                <>
                  {cleared.data!.cleared_by.join(", ")} erased {cleared.data!.cleared_by.length === 1 ? "its" : "their"}{" "}
                  stored codes. The self-tests have reset and will take 50 to 100 miles of driving
                  to finish again — until then the vehicle will not pass an emissions test.
                  Everything read before this is still in Sessions.
                </>
              ) : (
                <>
                  The request was accepted, but no module said it had finished. Read the codes
                  again to see whether they are gone.
                </>
              )}
              <Warnings warnings={cleared.warnings} />
            </div>
          </div>
        );
      })()}

      {phone && result?.success && dtcs.length>0 && (
        <button className="danger phone-clear" disabled={busy} onClick={()=>setClearing(true)}>
          <Glyph name="trash" size={19}/> Clear codes
        </button>
      )}
      {clearing && result?.success && !busy && (!fromCar || dtcs.length>0) && (
        <ClearCodesDialog
          moduleKey={moduleKey}
          codes={dtcs}
          onClose={() => setClearing(false)}
          onCleared={(r) => {
            setCleared(r);
            void read();
          }}
        />
      )}

      {savedTo && (
        <div className="banner info">
          <span className="b-code">saved</span>
          <span className="mono" style={{ fontSize: 12, wordBreak: "break-all" }}>{savedTo}</span>
        </div>
      )}
      <ErrorBanner error={error} />
      {result && !result.success && <FailedResult result={result} onEvidence={onEvidence} />}
      {result && <Warnings warnings={result.warnings} />}

      {result?.success && (
        <>
          <div className="section">
            <h2>
              {dtcs.length} code{dtcs.length === 1 ? "" : "s"}
              {result.data ? ` - ${result.data.confirmed_count} confirmed` : ""}
            </h2>
            {dtcs.length === 0 ? (
              <div className="card muted">
                {easy ? "This computer has no fault codes stored." : "No stored, pending or permanent codes on this module."}
                {/* One clean computer is not a clean car. This said "nothing has
                    gone wrong" while a full scan of the same truck found two. */}
                {onWholeCar && (
                  <>
                    <p>
                      It is one of {computers && computers > 1 ? computers : "several"} in this car, and
                      each keeps its own list.
                    </p>
                    <button onClick={onWholeCar}>See the whole car</button>
                  </>
                )}
              </div>
            ) : phone ? (
              // A card per code: a table of four columns does not fit a phone,
              // and the code is what somebody reads out to a mechanic.
              <div className="pc-dtc-list">
                {dtcs.map((d) => <DtcCard key={`${d.code}-${d.status}`} dtc={d} onAsk={ask && (() => ask([d]))} />)}
              </div>
            ) : (
              <div className="desk-split code-browser">
                <div className="card">
                  {dtcs.map((d,i)=><button key={d.code+d.status} className={"code-choice "+d.status}
                    aria-pressed={d===selected} onClick={()=>setIndex(i)}>
                    <span className="row"><Glyph name="engine"/><strong>{d.code}</strong>
                    <span className={"tag "+d.status}>{d.status}</span></span>
                    <small>{d.description??d.structural_summary??"No catalog entry"}</small>
                  </button>)}
                </div>
                <div className="card code-detail">
                  <div className="row"><span className="desk-icon amber"><Glyph name="engine"/></span>
                    <h2>{selected.code}</h2><span className={"tag "+selected.status}>{selected.status}</span>
                    <span className="tag">{selected.is_generic?"SAE generic":"Manufacturer-specific"}</span>
                    {selected.verification!=="verified"&&<span className="tag unverified">unverified</span>}
                  </div>
                  <h3>{selected.description??"No catalog description"}</h3>
                  <p className="muted">{selected.structural_summary}</p>
                  {selected.failure_type&&<p>How it failed: {selected.failure_type}</p>}
                  <hr/><div className="desk-between"><h2>Freeze frame</h2>
                    <button disabled={frameBusy} onClick={readFreezeFrame}><Glyph name="clock" size={16}/>{frameBusy?"Reading…":"Read frame"}</button></div>
                  {frame?.success&&frame.data?.stored&&frame.data.dtc===selected.code
                   ?<Metrics values={common.length===4?common:frameValues.slice(0,4)}/>
                   :<p className="muted">{!frame?"Read the saved conditions at the time of a fault.":frame.data?.dtc?"The saved frame belongs to "+frame.data.dtc+".":"No matching freeze frame available."}</p>}
                  <hr/>
                  {placesOf(dtcs).filter(p=>p.codes.includes(selected.code)&&p.codes.length>1).map(p=>
                    <div className="desk-between" key={p.key}>Same part or area
                      {p.codes.filter(code=>code!==selected.code).map(code=><button key={code} onClick={()=>setIndex(dtcs.findIndex(d=>d.code===code))}>{code}<Glyph name="next" size={14}/></button>)}
                    </div>)}
                  {ask&&<button className="desk-ask" onClick={()=>ask([selected])}><Glyph name="spark"/>Ask your mechanic about {selected.code}</button>}
                  {result.raw_evidence_ref!=null&&<button onClick={()=>onEvidence(result.raw_evidence_ref!)}>Raw evidence</button>}
                </div>
              </div>
            )}
            {/* "So what do I do?" follows "what is it?". One button for the
                whole list, because several codes are often one problem. */}
            {ask && dtcs.length > 1 && (
              <button className="primary ask-mechanic-all" onClick={() => ask(dtcs)}>
                Ask your mechanic about these {dtcs.length} codes
              </button>
            )}
            {/* "What is that, and where is it?" follows "what is wrong?". One
                picture per kind of part, under the codes that are about it:
                three codes about one filter are one filter. Shown without
                being asked for. It was a button on each row once, and nobody
                found it. */}
            {placesOf(dtcs).map((place) => (
              <div key={place.key} style={{ marginTop: 12 }}>
                <div className="faint pc-small" style={{ fontSize: 12, marginBottom: 4 }}>
                  <span className="mono">{place.codes.join(", ")}</span>
                  {place.codes.length === 1 ? " is about this:" : " are about this:"}
                </div>
                <WhereItIs placed={place.first} what={place.first.description ?? place.first.code} />
              </div>
            ))}
            {result.raw_evidence_ref != null && (
              <div className="provenance">
                <button className="ev" onClick={() => onEvidence(result.raw_evidence_ref!)}>
                  evidence #{result.raw_evidence_ref}
                </button>
                <span>read from {result.data?.modules_read.join(", ")}</span>
                <span>{result.execution_time_ms} ms</span>
              </div>
            )}
          </div>

          {frame && (
            <div className="section">
              <h2>{easy ? "Snapshot from when it broke" : `Freeze frame ${frame.data?.frame ?? 0}`}</h2>
              <PaneIntro kind="concept" id="freeze_frame" />
              {!frame.success ? (
                <FailedResult result={frame} onEvidence={onEvidence} />
              ) : frame.data?.stored === false ? (
                <div className="card muted">
                  {easy
                    ? "No snapshot is saved. The car saves one when it records an emissions fault, so a healthy car normally has none."
                    : `${frame.data.module} holds no freeze frame ${frame.data.frame}. One is stored with an emissions fault, and clearing codes erases it.`}
                </div>
              ) : (
                <>
                  <div className="card">
                    <div className="row">
                      <span className="tag">{frame.data?.dtc ?? "no code recorded"}</span>
                      <span className="muted">
                        {frame.data?.dtc_description ?? "no catalog description for this code"}
                      </span>
                    </div>
                    <div className="faint" style={{ marginTop: 6 }}>
                      A snapshot from when the fault was recorded. This is historical data - it is
                      deliberately kept out of the live series, because the difference is the whole
                      point of a freeze frame.
                    </div>
                  </div>
                  <Warnings warnings={frame.warnings} />
                  <div className="grid-2 pc-one-col" style={{ marginTop: 10 }}>
                    {frame.values.map((v) => (
                      <Value key={v.signal_id} value={v} onEvidence={onEvidence} />
                    ))}
                  </div>
                  {!frame.values.length && <div className="card muted">The frame held no parameters.</div>}
                </>
              )}
            </div>
          )}
        </>
      )}

      <PhoneActions>
        <button className="primary" onClick={() => void read()} disabled={busy}>
          {busy ? <Spinner label="Reading codes" /> : "Re-read codes"}
        </button>
      </PhoneActions>
    </div>
  );
}

/**
 * The distinct things a list of codes is about: one entry per kind of part,
 * or per area of the vehicle where the standard names no one part, with the
 * codes that point at it. Codes the standard does not place are left out.
 */
function placesOf(dtcs: Dtc[]): { key: string; first: Dtc; codes: string[] }[] {
  const places = new Map<string, { key: string; first: Dtc; codes: string[] }>();
  for (const dtc of dtcs) {
    if (!isPlaced(dtc)) continue;
    const key = dtc.part?.id ?? `zone:${dtc.region}`;
    const place = places.get(key) ?? { key, first: dtc, codes: [] };
    if (!place.codes.includes(dtc.code)) place.codes.push(dtc.code);
    places.set(key, place);
  }
  return [...places.values()];
}

function DtcCard({ dtc, onAsk }: { dtc: Dtc; onAsk?: () => void }) {
  return (
    <div className="card pc-dtc">
      <div className="pc-dtc-head">
        <span className="mono pc-dtc-code"><Glyph name={dtc.status==="pending"?"alert":"engine"}/> {dtc.code}</span>
        <span className={`tag ${dtc.status}`}>{dtc.status}</span>
      </div>
      <div className="pc-dtc-desc">
        {dtc.description ?? (
          <span className="faint">
            Not in the catalog. It decoded structurally as: {dtc.structural_summary ?? "unknown"}
          </span>
        )}
      </div>
      {dtc.failure_type && <div>How it failed: {dtc.failure_type}</div>}
      <div className="faint pc-small">
        {dtc.is_generic ? "SAE generic" : "manufacturer-specific"}
        {dtc.verification !== "verified" && <span className="tag unverified" style={{ marginLeft: 6 }}>unverified</span>}
      </div>
      {onAsk && (
        <button className="primary ask-mechanic" onClick={onAsk}>Ask your mechanic</button>
      )}
    </div>
  );
}
