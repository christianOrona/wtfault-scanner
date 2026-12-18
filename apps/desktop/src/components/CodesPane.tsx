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
  fromCar,
  moduleKey,
  onEvidence,
  onAskMechanic,
  vehicle,
}: {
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
  if (!moduleKey) return <div className="empty">Select a module.</div>;

  const dtcs = result?.data?.dtcs ?? [];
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
      <PaneIntro kind="concept" id="dtc" />
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 12 }}>
        <div className="row">
          <strong>Trouble codes</strong>
          {!easy && <span className="faint mono">{moduleKey}</span>}
        </div>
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
          <button onClick={() => void readFreezeFrame()} disabled={frameBusy || !result?.success}>
            {frameBusy ? <Spinner label="Reading" /> : "Read freeze frame"}
          </button>
          <button onClick={() => void read()} disabled={busy}>
            {busy ? <Spinner label="Reading" /> : "Re-read"}
          </button>
          <button
            disabled={!dtcs.length}
            onClick={exportCodes}
          >
            Export
          </button>
          {/* Deliberately last and styled as destructive. It is the one thing
              on this screen that changes the vehicle. */}
          <button
            className="danger"
            onClick={() => setClearing(true)}
            disabled={busy || !result?.success}
            title="Erase stored codes, freeze frames and self-test results. Cannot be undone."
          >
            Clear codes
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
                {easy ? "This computer has no fault codes stored. Nothing has gone wrong that it thought was worth writing down." : "No stored, pending or permanent codes on this module."}
              </div>
            ) : phone ? (
              // A card per code: a table of four columns does not fit a phone,
              // and the code is what somebody reads out to a mechanic.
              <div className="pc-dtc-list">
                {dtcs.map((d) => <DtcCard key={`${d.code}-${d.status}`} dtc={d} onAsk={ask && (() => ask([d]))} />)}
              </div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>Code</th>
                    <th>Status</th>
                    <th>Description</th>
                    <th>Source</th>
                    {ask && <th />}
                  </tr>
                </thead>
                <tbody>
                  {dtcs.map((d) => <DtcRow key={`${d.code}-${d.status}`} dtc={d} onAsk={ask && (() => ask([d]))} />)}
                </tbody>
              </table>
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

function DtcRow({ dtc, onAsk }: { dtc: Dtc; onAsk?: () => void }) {
  return (
    <>
      <tr>
        <td className="mono" style={{ fontWeight: 600 }}>{dtc.code}</td>
        <td><span className={`tag ${dtc.status}`}>{dtc.status}</span></td>
        <td>
          {dtc.description ?? (
            <span className="faint">
              Not in the catalog. It decoded structurally as: {dtc.structural_summary ?? "unknown"}
            </span>
          )}
        </td>
        <td className="faint">
          {dtc.is_generic ? "SAE generic" : "manufacturer-specific"}
          {dtc.verification !== "verified" && <span className="tag unverified" style={{ marginLeft: 6 }}>unverified</span>}
        </td>
        {onAsk && (
          <td>
            <button className="ask-mechanic" onClick={onAsk}>Ask your mechanic</button>
          </td>
        )}
      </tr>
    </>
  );
}

/** One code on a phone: the code big, its status beside it, then what it means. */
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
