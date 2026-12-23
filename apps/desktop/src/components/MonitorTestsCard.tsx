// On-board monitor test results (OBD service 06), and the question they answer:
// "what is about to go wrong that no warning light will tell me about?"
//
// A trouble code is a component that has *already* failed. Service 06 is the
// step before that: for each emissions self-test, the vehicle reports the value
// it measured next to the limit it judges that value by. A catalyst reading 0.58
// against a 0.60 limit is passing — no code, no light, nothing to see from the
// driver's seat — and it is going to stop passing. That gap is the whole reason
// this screen exists, and it is the reading that separates this from a code
// reader.
//
// Two honesty rules are visible in the UI:
//
//  * Pass, fail, and how close to the limit are *exact*, always. The measured
//    value and both limits arrive in the same unit, so comparing them needs no
//    knowledge of what that unit is.
//  * The scaled numbers do need that knowledge, and this build's unit table has
//    not been checked against a real vehicle. So they are shown as supporting
//    detail behind a disclosure, marked unverified, next to the raw counts.
//
// Plenty of vehicles — most built before roughly 2005 — do not implement service
// 06 at all. That is a fact about the vehicle and it is said plainly, not
// dressed up as an error.

import { useCallback, useEffect, useState } from "react";
import { api, describeError } from "../api/client";
import type { MonitorReading, MonitorTestsData, ToolResult } from "../api/types";
import { ErrorBanner, Spinner } from "./primitives";
import { WhereItIs, isPlaced } from "./WhereItIs";
import { Disclosure } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";
import { CheckCard, Stat, StatGrid } from "./stats";

/** Under this much of the limit band left, a passing result is worth flagging. */
const MARGINAL = 0.1;

/** How a single result should be read. */
type Standing = "failed" | "marginal" | "passed";

function standing(m: MonitorReading, threshold: number): Standing {
  if (!m.passed) return "failed";
  if (m.margin != null && m.margin < threshold) return "marginal";
  return "passed";
}

const TONE: Record<Standing, string> = {
  failed: "var(--serious)",
  marginal: "var(--caution)",
  passed: "var(--ok)",
};

const LABEL: Record<Standing, string> = {
  failed: "outside limits",
  marginal: "close to limit",
  passed: "within limits",
};

export function MonitorTestsCard({
  moduleKey,
  onEvidence,
}: {
  moduleKey: string | null;
  onEvidence: (ref: number) => void;
}) {
  const [result, setResult] = useState<ToolResult<MonitorTestsData> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);

  const read = useCallback(async () => {
    if (!moduleKey) return;
    setBusy(true);
    setError(null);
    try {
      setResult(await api.monitorTests(moduleKey));
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
    }
  }, [moduleKey]);

  useEffect(() => {
    setResult(null);
    void read();
  }, [read]);

  if (!moduleKey) return null;

  const data = result?.success ? result.data : null;

  return (
    <CheckCard
      title="Self-test measurements"
      intro={
        <>
          What the car measured, next to the limit it judges itself by — this is where a
          part that is wearing out shows up before it sets a code.
        </>
      }
      action={
        <button onClick={() => void read()} disabled={busy}>
          {busy ? <Spinner label="Reading" /> : "Re-check"}
        </button>
      }
      {...summarise(busy, !!error, result, data)}
    >
      <ErrorBanner error={error} />

      {result && !result.success && (
        <div className="banner caution" style={{ marginTop: 10, marginBottom: 0 }}>
          <span className="b-code">{result.error?.code ?? "unavailable"}</span>
          <span>{result.error?.message ?? "This module did not answer."}</span>
        </div>
      )}

      {data && !data.supported && data.layout_not_decoded && (
        <div className="banner info" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">not decoded</span>
          <span>
            {result?.warnings[0]?.message ??
              "This vehicle reports its self-test results in an older layout this app does not decode."}
          </span>
        </div>
      )}

      {data && !data.supported && !data.layout_not_decoded && (
        <div className="banner info" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">not offered</span>
          <span>
            This vehicle does not report its self-test measurements. It is optional, and
            most vehicles built before roughly 2005 leave it out. Nothing is wrong — this
            particular check simply is not available here.
          </span>
        </div>
      )}

      {data && data.supported && (
        <MonitorBody data={data} result={result!} onEvidence={onEvidence} />
      )}
    </CheckCard>
  );
}

/** The folded line on a phone. */
function summarise(
  busy: boolean,
  errored: boolean,
  result: ToolResult<MonitorTestsData> | null,
  data: MonitorTestsData | null | undefined,
): { summary?: string; tone?: string } {
  if (busy) return { summary: "Reading…" };
  if (errored || (result && !result.success)) return { summary: "Could not be read", tone: "var(--caution)" };
  if (!data) return {};
  if (!data.supported) {
    return { summary: data.layout_not_decoded ? "Older layout, not decoded" : "Not offered on this vehicle" };
  }
  const threshold = data.marginal_threshold ?? MARGINAL;
  const s = data.monitors.map((m) => standing(m, threshold));
  const failed = s.filter((x) => x === "failed").length;
  const marginal = s.filter((x) => x === "marginal").length;
  if (!s.length) return { summary: "No results yet" };
  if (failed) {
    return {
      summary: `${failed} outside limits${marginal ? ` · ${marginal} close` : ""}`,
      tone: TONE.failed,
    };
  }
  if (marginal) return { summary: `${marginal} of ${s.length} close to the limit`, tone: TONE.marginal };
  return { summary: `All ${s.length} within limits`, tone: TONE.passed };
}

function MonitorBody({
  data,
  result,
  onEvidence,
}: {
  data: MonitorTestsData;
  result: ToolResult<MonitorTestsData>;
  onEvidence: (ref: number) => void;
}) {
  const threshold = data.marginal_threshold ?? MARGINAL;
  const rows = data.monitors.map((m) => ({ m, s: standing(m, threshold) }));
  const failed = rows.filter((r) => r.s === "failed");
  const marginal = rows.filter((r) => r.s === "marginal");
  const phone = useIsPhone();

  if (rows.length === 0) {
    return (
      <div className="banner info" style={{ marginTop: 12, marginBottom: 0 }}>
        <span className="b-code">nothing yet</span>
        <span>
          This module offers self-test measurements but has not produced any. Monitors
          only run under specific conditions; a drive and a re-check usually fills them in.
        </span>
      </div>
    );
  }

  return (
    <>
      <StatGrid style={{ marginTop: 12, gap: 20 }} columns={3}>
        <Stat label="Tests reported" value={String(rows.length)} />
        <Stat
          label="Outside limits"
          value={String(failed.length)}
          tone={failed.length ? "var(--serious)" : "var(--ok)"}
        />
        <Stat
          label="Close to limit"
          value={String(marginal.length)}
          tone={marginal.length ? "var(--caution)" : "var(--ok)"}
        />
      </StatGrid>

      {/* On a phone: the verdict in one bold line, the reasoning behind Why?.
          The names of the parts stay in view, because they are the finding. */}
      {phone && marginal.length > 0 && (
        <div className="banner caution" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">wearing out</span>
          <div>
            <strong>
              {marginal.length} passing but close to failing: {marginal.map((r) => r.m.name).join(", ")}.
            </strong>
            <Disclosure summary="Why?">
              Nothing here has set a warning light, and nothing has to be fixed today. But
              these are the parts heading for a code. Worth pricing before you buy, and worth
              re-checking after a longer drive, since a single test can be unrepresentative.
            </Disclosure>
          </div>
        </div>
      )}
      {phone && failed.length > 0 && (
        <div className="banner serious" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">failing</span>
          <div>
            <strong>
              {failed.length} outside the car&apos;s own limits: {failed.map((r) => r.m.name).join(", ")}.
            </strong>
            <Disclosure summary="Why?">
              {failed.length === 1 ? "This self-test" : "These self-tests"} measured outside the
              limits the car itself sets. A failure here normally becomes a stored code and a
              warning light once the car has confirmed it on a second drive.
            </Disclosure>
          </div>
        </div>
      )}

      {!phone && marginal.length > 0 && (
        <div className="banner caution" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">wearing out</span>
          <div>
            <strong>
              {marginal.length} self-test{marginal.length === 1 ? " is" : "s are"} passing but
              close to failing.
            </strong>
            <div style={{ marginTop: 6 }}>
              Nothing here has set a warning light, and nothing has to be fixed today. But
              these are the parts heading for a code: {marginal.map((r) => r.m.name).join(", ")}.
              Worth pricing before you buy, and worth re-checking after a longer drive, since a
              single test can be unrepresentative.
            </div>
          </div>
        </div>
      )}

      {!phone && failed.length > 0 && (
        <div className="banner serious" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">failing</span>
          <div>
            <strong>
              {failed.length} self-test{failed.length === 1 ? "" : "s"} measured outside the
              limits the car itself sets.
            </strong>
            <div style={{ marginTop: 6 }}>
              {failed.map((r) => r.m.name).join(", ")}. A failure here normally becomes a stored
              code and a warning light once the car has confirmed it on a second drive.
            </div>
          </div>
        </div>
      )}

      {/* What each of those is and where to look, once per kind of part: an
          engine with four oxygen sensor tests close to the limit gets one
          picture of an oxygen sensor, not four. */}
      {distinctPlaces([...failed, ...marginal].map((r) => r.m)).map((m) => (
        <div key={`${m.mid}-${m.tid}`} style={{ marginTop: 10 }}>
          <WhereItIs placed={m} what={m.name} />
        </div>
      ))}

      {phone && !failed.length && !marginal.length && (
        <div className="banner info" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">all clear</span>
          <div>
            <strong>Every self-test is comfortably inside its limits.</strong>
            <Disclosure summary="Why?">
              Every self-test the car reported is comfortably inside its own limits — not just
              passing, but with room to spare. This is the strongest emissions evidence an
              OBD-II scan can give.
            </Disclosure>
          </div>
        </div>
      )}
      {!phone && !failed.length && !marginal.length && (
        <div className="banner info" style={{ marginTop: 12, marginBottom: 0 }}>
          <span className="b-code">all clear</span>
          <span>
            Every self-test the car reported is comfortably inside its own limits — not just
            passing, but with room to spare. This is the strongest emissions evidence an
            OBD-II scan can give.
          </span>
        </div>
      )}

      {phone && (
        <div className="faint pc-small" style={{ marginTop: 12 }}>
          Each bar fills toward the car&apos;s own limit: a full bar is about to fail.
        </div>
      )}
      <table style={{ marginTop: 12 }} className="pc-monitor">
        <tbody>
          {rows.map(({ m, s }) => (
            <tr key={`${m.mid}-${m.tid}`}>
              <td>
                {m.name}
                {m.unknown_monitor && (
                  <span className="faint pc-small" style={{ marginLeft: 6, fontSize: 11 }}>
                    not in this build's catalogue
                  </span>
                )}
                {m.system && (
                  <div className="faint pc-small" style={{ fontSize: 11 }}>
                    {m.system}
                  </div>
                )}
              </td>
              <td style={{ width: 150 }}>
                <MarginBar margin={m.margin} standing={s} />
              </td>
              <td style={{ width: 130 }}>
                <span className="tag" style={{ color: TONE[s], borderColor: "var(--line)" }}>
                  {LABEL[s]}
                </span>
              </td>
            </tr>
          ))}
        </tbody>
      </table>

      <details style={{ marginTop: 10 }} className="pc-fold">
        <summary className="faint" style={{ cursor: "pointer", fontSize: 12 }}>
          the numbers behind each test
        </summary>
        <div className="banner info" style={{ marginTop: 8 }}>
          <span className="b-code">unverified</span>
          <span>
            Pass, fail and how close to the limit are exact — the car sends the measurement
            and its limits in the same unit, so comparing them needs nothing from us. Turning
            them into volts or degrees does, and that conversion table has not been checked
            against a real vehicle by this project. Raw counts are shown alongside.
          </span>
        </div>
        <table style={{ marginTop: 6 }} className="pc-stack">
          <thead>
            <tr>
              <th>Test</th>
              <th>Measured</th>
              <th>Limits</th>
              <th>Raw</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ m }) => (
              <tr key={`raw-${m.mid}-${m.tid}`}>
                <td className="mono" data-label="Test">
                  {hex(m.mid)}.{hex(m.tid)}
                  {phone && <span className="faint pc-sans"> {m.name}</span>}
                </td>
                <td className="mono" data-label="Measured">{scaled(m.value, m.unit)}</td>
                <td className="mono" data-label="Limits">
                  {scaled(m.min, m.unit)} – {scaled(m.max, m.unit)}
                </td>
                <td className="mono faint" data-label="Raw">
                  {m.raw.value} in {m.raw.min}–{m.raw.max}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>

      {result.raw_evidence_ref != null && (
        <div className="provenance">
          <button className="ev" onClick={() => onEvidence(result.raw_evidence_ref!)}>
            evidence #{result.raw_evidence_ref}
          </button>
          <span>read from {result.module}</span>
        </div>
      )}
    </>
  );
}

/** The first test for each kind of part, or each zone where no part is named. */
function distinctPlaces(tests: MonitorReading[]): MonitorReading[] {
  const seen = new Set<string>();
  return tests.filter((m) => {
    if (!isPlaced(m)) return false;
    const key = m.part?.id ?? `zone:${m.region}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/**
 * How much of the limit band is left, drawn.
 *
 * The bar fills toward the limit, so a short bar is healthy and a full bar is
 * about to fail — which is the direction a person reads intuitively. A failed
 * test is drawn full rather than overflowing.
 */
function MarginBar({ margin, standing }: { margin: number | null; standing: Standing }) {
  if (margin == null) {
    return (
      <span className="faint pc-small" style={{ fontSize: 11 }}>
        limits give no range
      </span>
    );
  }
  // margin is headroom (0.5 = mid-band, 0 = at the limit). Invert it so the bar
  // grows as the part gets worse.
  const used = standing === "failed" ? 1 : Math.min(1, Math.max(0, 1 - margin / 0.5));
  return (
    <div className="pc-margin" title={`${Math.round(margin * 100)}% of the limit band remaining`}>
      <div
        style={{
          height: 6,
          borderRadius: 3,
          background: "var(--bg-inset)",
          border: "1px solid var(--line-soft)",
          overflow: "hidden",
        }}
      >
        <div style={{ width: `${used * 100}%`, height: "100%", background: TONE[standing] }} />
      </div>
      <div className="faint pc-small" style={{ fontSize: 11, marginTop: 2 }}>
        {standing === "failed" ? "past the limit" : `${Math.round(margin * 100)}% margin left`}
      </div>
    </div>
  );
}

function hex(n: number): string {
  return n.toString(16).toUpperCase().padStart(2, "0");
}

function scaled(v: number | null, unit: string | null): string {
  if (v == null) return "—";
  const n = Math.abs(v) >= 100 ? v.toFixed(0) : v.toFixed(3).replace(/0+$/, "").replace(/\.$/, "");
  return unit ? `${n} ${unit}` : n;
}
