// Choosing what to connect to. Two paths: the virtual truck, or a real adapter
// on a COM port.
//
// The probe is a deliberate action because it briefly opens every port. Ports
// that fail to open are shown WITH their reason - "COM3 is in use by another
// program" is usually the answer the user actually needs.

import { useCallback, useEffect, useState, type ReactNode } from "react";
import { api, describeError } from "../api/client";
import type { Health, PortsResponse, ProbedPort, SerialPortInfo, ToolResult, ConnectData } from "../api/types";
import { ErrorBanner, FailedResult, Spinner } from "./primitives";
import { Glyph } from "./Instruments";
import appIcon from "../assets/icon.png";
import { Disclosure } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";
import { useBackHandler } from "../hooks/useBackHandler";

/** The Android build reaches a paired adapter by name, not through a COM port. */
const onAndroid = /Android/i.test(navigator.userAgent);

type Transport = "simulator" | "serial";

export function ConnectDialog({
  health,
  onConnected,
  onDismiss,
  onAsk,
  onBack,
}: {
  health: Health | null;
  onConnected: () => void;
  /** Close without connecting, to browse stored sessions. */
  onDismiss?: () => void;
  /** Close without connecting, to show the assistant a photo or a video. */
  onAsk?: () => void;
  /** What Android Back does while this is open. Defaults to `onDismiss`. */
  onBack?: () => void;
}) {
  const phone = useIsPhone();
  // On a phone this is a full screen, so Back should close it like one rather
  // than leave the app from behind it.
  const back = onBack ?? onDismiss;
  useBackHandler(phone && !!back, () => back?.());
  const [transport, setTransport] = useState<Transport>(
    health?.default_transport === "serial" ? "serial" : "simulator",
  );
  const [scenario, setScenario] = useState(health?.default_scenario ?? "healthy");
  const [vehicle, setVehicle] = useState(health?.default_vehicle ?? "f250");
  const [port, setPort] = useState("");
  const [label, setLabel] = useState("");

  const [ports, setPorts] = useState<PortsResponse | null>(null);
  const [probing, setProbing] = useState(false);
  const [portError, setPortError] = useState<{ code: string; message: string } | null>(null);

  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [failed, setFailed] = useState<ToolResult<ConnectData> | null>(null);

  const loadPorts = useCallback(async (probe: boolean) => {
    setProbing(true);
    setPortError(null);
    try {
      const res = await api.ports(probe);
      setPorts(res);
      // Preselect the first port that answered like an ELM327, else the first
      // hint. A phone lists headphones and cars too, so with no hint there the
      // person picks; an entry saying why the list is empty is still selected,
      // because that is what shows the reason.
      const first =
        res.ports.find((p) => isProbed(p) && p.identification?.elm327_compatible) ??
        res.ports.find((p) => (isProbed(p) ? p.port : p).likely_obd_adapter) ??
        res.ports.find((p) => !onAndroid || (isProbed(p) ? p.port : p).unusable_because);
      setPort(first ? (isProbed(first) ? first.port : first).name : "");
    } catch (e) {
      setPortError(describeError(e));
    } finally {
      setProbing(false);
    }
  }, []);

  useEffect(() => {
    if (transport === "serial" && !ports) void loadPorts(false);
  }, [transport, ports, loadPorts]);

  async function connect() {
    setBusy(true);
    setError(null);
    setFailed(null);
    try {
      const result = await api.connect({
        transport,
        ...(transport === "serial" ? { port } : { scenario, vehicle }),
        ...(label.trim() ? { label: label.trim() } : {}),
      });
      // 200 only means it ran. A degraded connect still succeeds - the adapter
      // being fine and the truck answering are different facts - so the caller
      // renders the warning; only an actual failure keeps us on this screen.
      if (!result.success) {
        setFailed(result);
        return;
      }
      onConnected();
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
    }
  }

  const canConnect = !busy && (transport === "simulator" ? !!scenario : !!port);

  return (
    <div className="overlay connect-overlay">
      <div className="dialog connect-dialog">
        <div className="row" style={{ justifyContent: "space-between", alignItems: "flex-start" }}>
          <h1><img src={appIcon} alt="" width={44} height={44}/>Connect</h1>
          {/* Dismissable on purpose: every past scan is stored, and blocking the
              whole window behind this dialog made previous sessions
              unreachable without a vehicle to hand. */}
          {onDismiss && (
            <button onClick={onDismiss} title="Close and browse past scans">
              {/* Said in full on a phone, where there is no tooltip to say
                  where Close goes. */}
              {phone ? "Browse past scans" : "Close"}
            </button>
          )}
        </div>
        <p className="muted">
          {health
            ? "Just ask your car what the fuck is wrong."
            : "Looking for the diagnostic core..."}
        </p>

        <ErrorBanner error={error} />
        {failed && <FailedResult result={failed} />}

        <div className="field">
          <label>Connect to</label>
          <div className="seg">
            <button
              aria-pressed={transport === "simulator"}
              onClick={() => setTransport("simulator")}
            >
              <Glyph name="car" size={28}/> Virtual vehicle
            </button>
            <button aria-pressed={transport === "serial"} onClick={() => setTransport("serial")}>
              <Glyph name="bt" size={28}/> Real adapter
            </button>
          </div>
        </div>

        {transport === "simulator" ? (
          <>
          {!!health?.vehicles?.length && (
            <div className="field">
              <label>{phone && <Glyph name="garage" size={17}/>} Vehicle</label>
              <select value={vehicle} onChange={(e) => setVehicle(e.target.value)}>
                {health.vehicles.map((v) => (
                  <option key={v.id} value={v.id}>{v.id}</option>
                ))}
              </select>
              <span className="faint">
                {health.vehicles.find((v) => v.id === vehicle)?.description}
              </span>
            </div>
          )}
          <div className="field">
            <label>{phone && <Glyph name="features" size={17}/>} Scenario</label>
            <select value={scenario} onChange={(e) => setScenario(e.target.value)}>
              {(health?.scenarios ?? []).map((s) => (
                <option key={s.id} value={s.id}>{s.id}</option>
              ))}
            </select>
            <span className="faint">
              {health?.scenarios.find((s) => s.id === scenario)?.description}
            </span>
          </div>
          </>
        ) : (
          <div className="field">
            <label>{onAndroid ? "Paired adapter" : "Serial port"}</label>
            <ErrorBanner error={portError} />
            {/* On a phone, each adapter is a row to tap rather than an entry
                in a drop-down, so the list and the hints on it are visible
                without opening anything. */}
            {phone && !!ports?.ports.length && (
              <div className="menu-list connect-ports" role="radiogroup" aria-label={onAndroid ? "Paired adapter" : "Serial port"}>
                {ports.ports.map((p) => {
                  const info = isProbed(p) ? p.port : p;
                  const sub = [
                    onAndroid && info.product ? info.name : info.kind,
                    info.likely_obd_adapter ? "likely OBD (by name)" : null,
                    info.unusable_because ? "can't use, see below" : null,
                  ].filter(Boolean).join(" · ");
                  return (
                    <button
                      key={info.name}
                      className="menu-row"
                      role="radio"
                      aria-checked={port === info.name}
                      onClick={() => setPort(info.name)}
                    >
                      <span className="menu-label">
                        {onAndroid && info.product ? info.product : info.name}
                      </span>
                      {sub && <span className="menu-detail">{sub}</span>}
                    </button>
                  );
                })}
              </div>
            )}
            <div className="row connect-port-row">
              <select
                className="desktop-only"
                value={port}
                onChange={(e) => setPort(e.target.value)}
                style={{ flex: 1, minWidth: 180 }}
              >
                {!ports?.ports.length && <option value="">no ports found</option>}
                {ports?.ports.map((p) => {
                  const info = isProbed(p) ? p.port : p;
                  return (
                    <option key={info.name} value={info.name}>
                      {onAndroid && info.product ? info.product : info.name}
                      {!onAndroid && info.kind ? ` - ${info.kind}` : ""}
                      {info.likely_obd_adapter ? " (likely OBD)" : ""}
                    </option>
                  );
                })}
              </select>
              <button onClick={() => void loadPorts(false)} disabled={probing}>Refresh</button>
              {/* Probing opens serial ports; Android has none to open, it
                  reaches a paired adapter by name. */}
              {!onAndroid && (
                <button onClick={() => void loadPorts(true)} disabled={probing}>
                  {probing ? <Spinner label="Probing" /> : "Probe"}
                </button>
              )}
            </div>

            <UnusablePort ports={ports} port={port} />

            <span className="faint">
              {onAndroid
                ? "Adapters paired in Android's Bluetooth settings are listed by name. "
                : "A paired Bluetooth ELM327 shows up as an outgoing COM port. "}
              The &quot;likely OBD&quot; hint is name-based only{onAndroid ? ", so tap yours even if it is not marked." : " - probe to confirm."}
            </span>

            {ports?.probed && <ProbeResults ports={ports.ports} />}

            {/* The first screen must never be a dead end.
                The desktop build defaults to the real adapter, so someone
                opening it before pairing one lands here with an empty list and
                a disabled button, and nothing tells them the app is fully
                usable right now against the virtual vehicle. */}
            {!ports?.ports.length && !probing && (
              <div className="banner info" style={{ marginTop: 8 }}>
                <span className="b-code">no adapter</span>
                <div>
                  {phone && (
                    <div>No paired adapters yet, so there is nothing to connect to.</div>
                  )}
                  <PhoneCollapse phone={phone} summary="How to pair one">
                    {onAndroid ? (
                      <>
                        {!phone && "No paired adapters yet, so there is nothing to connect to. "}
                        To pair one: Settings &gt; Connected devices &gt; Pair new device (PIN is usually 1234
                        or 0000), then press Refresh.
                      </>
                    ) : (
                      <>
                        No COM ports yet, so there is nothing to connect to. To pair one: Settings
                        &gt; Bluetooth &amp; devices &gt; Add device (PIN is usually 1234 or 0000),
                        then use the <strong>Outgoing</strong> port under More Bluetooth options
                        &gt; COM Ports.
                      </>
                    )}
                    <div style={{ marginTop: 8 }}>
                      You do not need one to try the app. The virtual vehicles (a 2019 F-250, a
                      2023 Odyssey and a 2004 Toyota) have real faults to find.
                    </div>
                  </PhoneCollapse>
                  <button
                    className="primary"
                    style={{ marginTop: 8 }}
                    onClick={() => setTransport("simulator")}
                  >
                    Use the virtual vehicle instead
                  </button>
                </div>
              </div>
            )}
          </div>
        )}

        <div className="field">
          <label>Session label (optional)</label>
          <input
            type="text"
            value={label}
            placeholder="e.g. morning scan, cold start"
            onChange={(e) => setLabel(e.target.value)}
          />
        </div>

        {onAsk && (
          <button className="connect-ask" onClick={onAsk}>
            <Glyph name="camera" size={20} /> Ask about a photo or video instead
          </button>
        )}

        {/* On a phone this row is pinned to the bottom of the screen and the
            button takes its width, so it is never scrolled out of reach. */}
        <div className="row connect-actions" style={{ justifyContent: "flex-end", marginTop: 16 }}>
          <button className="primary" disabled={!canConnect} onClick={() => void connect()}>
            {busy ? <Spinner label="Connecting" /> : "Connect"}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * The reason the selected port cannot work, when there is one. On Android this
 * is where "Bluetooth is off" or "allow the permission" appears, instead of an
 * empty list with no explanation.
 */
function UnusablePort({ ports, port }: { ports: PortsResponse | null; port: string }) {
  const selected = ports?.ports
    .map((p) => (isProbed(p) ? p.port : p))
    .find((p) => p.name === port);
  if (!selected?.unusable_because) return null;
  return (
    <div className="banner caution" style={{ marginTop: 8 }}>
      <span className="b-code">can&apos;t use</span>
      <div>{selected.unusable_because}</div>
    </div>
  );
}

function ProbeResults({ ports }: { ports: (SerialPortInfo | ProbedPort)[] }) {
  return (
    <div className="card" style={{ marginTop: 8 }}>
      <table className="probe-table">
        <thead>
          <tr><th>Port</th><th>Answered</th><th>Detail</th></tr>
        </thead>
        <tbody>
          {ports.map((p) => {
            const info = isProbed(p) ? p.port : p;
            const id = isProbed(p) ? p.identification : null;
            const err = isProbed(p) ? p.error : null;
            return (
              <tr key={info.name}>
                <td className="mono" data-label="Port">{info.name}</td>
                <td data-label="Answered">
                  {err ? <span className="tag">no</span>
                    : id?.elm327_compatible ? <span className="tag confirmed" style={{ color: "var(--ok)", borderColor: "#1e4a26", background: "#12251a" }}>ELM327</span>
                    : id?.responded ? <span className="tag">responded</span>
                    : <span className="tag">silent</span>}
                </td>
                <td className="faint" data-label="Detail">
                  {err ? `${err.code}: ${err.message}`
                    : id?.banner ?? id?.description ?? "no banner at any line speed"}
                  {id?.elapsed_ms != null && <span className="mono"> ({id.elapsed_ms} ms)</span>}
                  {/* Which speed a wired cable answered at. Worth showing: it
                      is the setting that most often makes a working adapter
                      look dead, and it is invisible everywhere else. */}
                  {id?.baud_rate != null && (
                    <span className="mono"> at {id.baud_rate} baud</span>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** On a phone, long help folds into a disclosure; the desktop shows it as it
 *  always has. The words are the same either way. */
function PhoneCollapse({
  phone,
  summary,
  children,
}: {
  phone: boolean;
  summary: string;
  children: ReactNode;
}) {
  if (!phone) return <div>{children}</div>;
  return <Disclosure summary={summary}>{children}</Disclosure>;
}

function isProbed(p: SerialPortInfo | ProbedPort): p is ProbedPort {
  return typeof (p as ProbedPort).port === "object";
}
