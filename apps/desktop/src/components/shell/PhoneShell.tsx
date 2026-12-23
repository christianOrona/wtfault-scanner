// The phone's frame around the panes: one line of app bar at the top, five
// destinations at the bottom, and sheets for the things the desktop keeps in a
// sidebar and a header.
//
// # Why a different frame rather than the desktop one squeezed
//
// The desktop header carried a brand, two status lights, an adapter name, a VIN,
// a mode switch and two buttons; the sidebar carried up to thirty-six modules;
// the tab strip carried eleven words. On a 400 px screen all of that wrapped,
// stacked and pushed the pane it was framing below the fold, and the eleven tabs
// scrolled sideways where nobody found the last six. A phone gets one thumb's
// worth of chrome: where you are, what you are looking at, whether the car is
// answering, and five places to go. Everything else is one tap away in a sheet,
// and none of it is dropped.
//
// Nothing here holds state of its own beyond whether a detail is expanded. App
// owns the tab, the module, the sheets; these only draw them.

import type { ReactNode } from "react";
import type {
  AdapterStatus, AgentStatus, ConnectionState, ModuleRecord, VinDecoded,
} from "../../api/types";
import { ExplainToggle, useExplain } from "../../explain";
import { Disclosure, Sheet } from "../phone";
import { Pill, stateDetail } from "../primitives";
import { VinLookupPanel } from "../VinLookupPanel";
import { Glyph } from "../Instruments";
import { NavIcon } from "./icons";
import { MORE_TABS, NEEDS_CAR, PHONE_TITLE, hintOf, type PhoneDest, type Tab } from "./tabs";

/* ------------------------------------------------------------------ */
/* app bar                                                             */
/* ------------------------------------------------------------------ */

/** A module's name short enough for a chip: "Powertrain control module (PCM)"
 *  becomes "PCM". Falls back to the start of the name, then the address. */
export function shortModuleName(m: ModuleRecord | undefined | null): string | null {
  if (!m) return null;
  const name = m.name?.trim();
  if (name) {
    const acronym = /\(([A-Za-z0-9-]{2,8})\)\s*$/.exec(name);
    if (acronym) return acronym[1];
    return name;
  }
  return m.address;
}

/** The connection chip's words and colour. Short on purpose: the full state,
 *  with its reason, is in the sheet the chip opens. */
export function phoneConnection(
  connected: boolean,
  state: ConnectionState | undefined,
): { label: string; cls: string } {
  if (!connected || !state || state.state === "disconnected") return { label: "Not connected", cls: "" };
  switch (state.state) {
    case "ready": return { label: "Connected", cls: "ready" };
    case "degraded": return { label: "Degraded", cls: "degraded" };
    case "failed": return { label: "Failed", cls: "failed" };
    case "reconnecting": return { label: "Reconnecting", cls: "busy" };
    default: return { label: "Connecting", cls: "busy" };
  }
}

export function AppBar({
  title,
  screen,
  onBack,
  moduleChip,
  connection,
  noModel,
  onConnection,
}: {
  title: string;
  screen: Tab | "more";
  /** Present on a screen reached from More: the arrow back to the list. */
  onBack?: () => void;
  /** The selected module, on screens that read one. */
  moduleChip?: { label: string; onOpen: () => void } | null;
  connection: { label: string; cls: string };
  /** The assistant has no model, which is a separate fact from the adapter. */
  noModel: boolean;
  onConnection: () => void;
}) {
  return (
    <header className="appbar">
      {onBack && (
        <button className="appbar-back" onClick={onBack} aria-label="Back to More">
          <span aria-hidden="true">‹</span>
        </button>
      )}
      <span className="screen-symbol"><Glyph name={({inspect:"check",ask:"ask",live:"rpm",codes:"engine",fullscan:"grid",tests:"check",garage:"garage",features:"features",adapter:"bt",recorder:"record",sessions:"clock",settings:"gear",more:"grid"})[screen]} size={20}/></span>
      <h1 className="appbar-title">{title}</h1>
      {moduleChip && (
        <button
          className="appbar-chip appbar-module"
          onClick={moduleChip.onOpen}
          aria-haspopup="dialog"
          aria-label={`Module: ${moduleChip.label}. Change module`}
        >
          <span className="appbar-chip-text">{moduleChip.label}</span>
          <span aria-hidden="true" className="appbar-caret">▾</span>
        </button>
      )}
      <span className="appbar-spacer" />
      <button
        className={`appbar-chip appbar-conn ${connection.cls}`}
        onClick={onConnection}
        aria-haspopup="dialog"
        aria-label={`${connection.label}${noModel ? ", AI not set up" : ""}. Connection details`}
      >
        <span className={`dot ${connection.cls}`} />
        <span className="appbar-chip-text">{connection.label}</span>
        {/* Two separate facts, as on the desktop header: the adapter can be
            perfect with no model set up, and the other way round. */}
        {noModel && <span className="appbar-nomodel">no AI</span>}
      </button>
    </header>
  );
}

/* ------------------------------------------------------------------ */
/* bottom navigation                                                   */
/* ------------------------------------------------------------------ */

const NAV: { dest: PhoneDest; label: string }[] = [
  { dest: "check", label: "Check" },
  { dest: "codes", label: "Codes" },
  { dest: "live", label: "Live" },
  { dest: "ask", label: "Ask" },
  { dest: "more", label: "More" },
];

export function BottomNav({
  active,
  onSelect,
  asking = 0,
}: {
  active: PhoneDest;
  onSelect: (dest: PhoneDest) => void;
  /** Questions about facts that only the person can settle. */
  asking?: number;
}) {
  return (
    <nav className="bottomnav" aria-label="Screens">
      {NAV.map((n) => (
        <button
          key={n.dest}
          className="bottomnav-item"
          aria-current={active === n.dest ? "page" : undefined}
          onClick={() => onSelect(n.dest)}
        >
          <NavIcon dest={n.dest} />
          <span className="bottomnav-label">{n.label}</span>
          {n.dest === "more" && asking > 0 && (
            <span className="bottomnav-badge" aria-label={`${asking} to decide`}>{asking}</span>
          )}
        </button>
      ))}
    </nav>
  );
}

/* ------------------------------------------------------------------ */
/* segmented control under the app bar (Codes, Live)                   */
/* ------------------------------------------------------------------ */

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: { id: T; label: string }[];
  value: T;
  onChange: (id: T) => void;
  label: string;
}) {
  return (
    <div className="phone-seg" role="tablist" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.id}
          role="tab"
          aria-selected={value === o.id}
          onClick={() => onChange(o.id)}
        >
          <Glyph name={o.id==="live"?"rpm":o.id==="tests"?"check":o.id==="codes"?"engine":"grid"} size={18}/> {o.label}
        </button>
      ))}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* one-line strips (banners, collapsed)                                */
/* ------------------------------------------------------------------ */

/**
 * A banner folded to one line. The whole line is the button: it opens the
 * detail in a sheet, or expands it in place. A strip says the most important
 * thing first, because it is the only part most people will read.
 */
export function PhoneStrip({
  tone,
  children,
  onClick,
  expanded,
  spin = false,
  className,
}: {
  tone: "info" | "caution" | "serious" | "ok";
  children: ReactNode;
  /** Without one, the strip is a plain status line with nothing behind it. */
  onClick?: () => void;
  /** For a strip that expands in place rather than opening a sheet. */
  expanded?: boolean;
  spin?: boolean;
  className?: string;
}) {
  const mark = spin
    ? <span className="spin" aria-hidden="true" />
    : <span className={`phone-strip-mark ${tone}`} aria-hidden="true" />;
  const cls = `phone-strip ${tone}${className ? ` ${className}` : ""}`;
  if (!onClick) {
    return (
      <div className={cls} role="status">
        {mark}
        <span className="phone-strip-text">{children}</span>
      </div>
    );
  }
  return (
    <button
      className={cls}
      onClick={onClick}
      aria-expanded={expanded}
      aria-haspopup={expanded === undefined ? "dialog" : undefined}
    >
      {mark}
      <span className="phone-strip-text">{children}</span>
      <span className="phone-strip-chev" aria-hidden="true">{expanded === undefined ? "›" : expanded ? "▴" : "▾"}</span>
    </button>
  );
}

/* ------------------------------------------------------------------ */
/* More                                                                */
/* ------------------------------------------------------------------ */

/** A screen, not a sheet: these are places, and Back returns to this list. */
export function MoreScreen({
  connected,
  onPick,
  asking = 0,
}: {
  connected: boolean;
  onPick: (tab: Tab) => void;
  asking?: number;
}) {
  return (
    <div className="pane more-screen">
      <div className="menu-list">
        {MORE_TABS.map((t) => {
          const offline = !connected && NEEDS_CAR.has(t);
          return (
            <button
              key={t}
              className="menu-row more-row"
              disabled={offline}
              onClick={() => onPick(t)}
            >
              <span className={"menu-symbol icon-"+t}><Glyph name={({garage:"garage",features:"features",adapter:"bt",recorder:"record",sessions:"clock",settings:"gear"} as Record<string,string>)[t]}/></span>
              <span className="menu-label">
                {PHONE_TITLE[t]}
                {t === "garage" && asking > 0 && <span className="tag pending more-asking">{asking} to decide</span>}
              </span>
              <span className="menu-detail">
                {offline ? "Connect to a vehicle first." : hintOf(t)}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* not connected                                                       */
/* ------------------------------------------------------------------ */

const OFFLINE_LINE: Partial<Record<PhoneDest, string>> = {
  check: "Plug the adapter in, turn the key on, and connect. The app then checks the car and tells you what matters first.",
  codes: "Fault codes are read from the car itself, so this needs a connection.",
  live: "Live readings come from the car while it runs, so this needs a connection.",
  ask: "The assistant answers from what it reads off the car, so connect first.",
  more: "This screen reads from the car, so it needs a connection.",
};

export function NotConnected({
  dest,
  onConnect,
  onBrowse,
}: {
  dest: PhoneDest;
  onConnect: () => void;
  onBrowse: () => void;
}) {
  return (
    <div className="pane">
      <div className="phone-empty">
        <h2>Connect to a vehicle</h2>
        <p className="muted">{OFFLINE_LINE[dest]}</p>
        <button className="primary" onClick={onConnect}>Connect</button>
        <button onClick={onBrowse}>Browse past scans</button>
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/* module picker                                                       */
/* ------------------------------------------------------------------ */

function identityLine(m: ModuleRecord): string | null {
  const i = m.identity;
  if (!i) return null;
  const parts: string[] = [];
  if (i.spare_part_number) parts.push(`part ${i.spare_part_number}`);
  if (i.system_supplier) parts.push(i.system_supplier);
  if (i.hardware_number) parts.push(`hw ${i.hardware_number}`);
  if (i.supplier_software_version) parts.push(`sw ${i.supplier_software_version}`);
  return parts.length ? parts.join(" · ") : null;
}

export function ModuleSheet({
  open,
  onClose,
  modules,
  selected,
  onSelect,
  scanning,
  onRescan,
}: {
  open: boolean;
  onClose: () => void;
  modules: ModuleRecord[];
  selected: string | null;
  onSelect: (moduleKey: string) => void;
  /** A scan is under way, so an empty list is not yet an answer. */
  scanning: boolean;
  onRescan: () => void;
}) {
  const { easy, text } = useExplain();
  const about = text("concept", "module_picker");
  // Split by bus, as on the desktop sidebar: the two groups answer different
  // questions, and a flat list invites somebody to open a door module and
  // wonder why there is no engine data in it.
  const engine = modules.filter((m) => m.answers_obd2 !== false);
  const body = modules.filter((m) => m.answers_obd2 === false);

  const row = (m: ModuleRecord) => {
    const ident = identityLine(m);
    const selfNamed = m.identity?.system_name && m.identity.system_name === m.name;
    return (
      <button
        key={m.id}
        className="menu-row module-row"
        aria-selected={m.module_key === selected}
        onClick={() => { onSelect(m.module_key); onClose(); }}
      >
        <span className="menu-label">{m.name ?? `Module at ${m.address}`}</span>
        {/* Identifiers are Advanced detail. Easy keeps the name only. */}
        {!easy && (
          <span className="menu-detail mono">
            {m.module_key} - {m.address}
            {selfNamed ? " · name reported by the module (UDS F197)" : ""}
          </span>
        )}
        {!easy && ident && <span className="menu-detail mono">{ident}</span>}
      </button>
    );
  };

  return (
    <Sheet
      open={open}
      onClose={onClose}
      tall
      title={`${easy ? "Computers in your car" : "Modules"} (${modules.length})`}
    >
      {engine.length > 0 && (
        <>
          <h3 className="list-group">Engine and emissions ({engine.length})</h3>
          <div className="menu-list">{engine.map(row)}</div>
        </>
      )}
      {body.length > 0 && (
        <>
          <h3 className="list-group">Body and comfort ({body.length})</h3>
          <Disclosure summary="Why these have no live data">
            Doors, seats, lighting and the dash. These hold most of what can be
            configured, and they do not report engine sensors or emissions data —
            so Live data and Readiness have nothing to show for them.
          </Disclosure>
          <div className="menu-list">{body.map(row)}</div>
        </>
      )}
      {!modules.length && (
        <div className="phone-empty">
          {scanning ? (
            <p className="muted">Still looking. Modules appear here as they answer.</p>
          ) : (
            <>
              <p className="muted">No modules found.</p>
              <button onClick={() => { onClose(); onRescan(); }}>Rescan</button>
            </>
          )}
        </div>
      )}
      {about && (
        <Disclosure summary={easy ? "What are these?" : "About this list"}>
          <span style={{ whiteSpace: "pre-line" }}>{about}</span>
        </Disclosure>
      )}
    </Sheet>
  );
}

/* ------------------------------------------------------------------ */
/* connection                                                          */
/* ------------------------------------------------------------------ */

export function ConnectionSheet({
  open,
  onClose,
  connected,
  adapter,
  agent,
  vin,
  vinDecoded,
  busy,
  onRescan,
  onDisconnect,
  onConnect,
  onOpenSettings,
}: {
  open: boolean;
  onClose: () => void;
  connected: boolean;
  adapter: AdapterStatus | null;
  agent: AgentStatus | null;
  vin: string | null;
  vinDecoded: VinDecoded | undefined;
  /** What the app is doing, while Rescan and Disconnect have to wait. */
  busy: string | null;
  onRescan: () => void;
  onDisconnect: () => void;
  onConnect: () => void;
  onOpenSettings: () => void;
}) {
  const detail = adapter ? stateDetail(adapter.state) : null;
  return (
    <Sheet
      open={open}
      onClose={onClose}
      title="Connection"
      tall={connected}
      footer={
        !connected ? (
          <button className="primary" onClick={() => { onClose(); onConnect(); }}>
            Connect to a vehicle
          </button>
        ) : undefined
      }
    >
      <section className="conn-section">
        <h3>Vehicle</h3>
        {!connected ? (
          <div className="muted">No vehicle connected.</div>
        ) : vin ? (
          <>
            <div className="mono conn-vin">{vin}</div>
            {vinDecoded && (
              <div className="muted">
                {[
                  vinDecoded.manufacturer ?? "manufacturer not decoded",
                  vinDecoded.model_year ? `model year ${vinDecoded.model_year}` : "model year unknown",
                  vinDecoded.region,
                ].filter(Boolean).join(" · ")}
              </div>
            )}
            {vinDecoded && !vinDecoded.check_digit_valid && (
              <div className="banner serious" style={{ marginTop: 8, marginBottom: 0 }}>
                <span className="b-code">check digit</span>
                <span>This VIN fails its own SAE check digit.</span>
              </div>
            )}
            {vinDecoded && <VinLookupPanel connected={connected} vin={vinDecoded.vin} />}
          </>
        ) : (
          <div className="muted">The VIN has not been read yet.</div>
        )}
      </section>

      <section className="conn-section">
        <h3>Adapter</h3>
        {adapter ? (
          <>
            <div className="conn-line">
              <Pill state={adapter.state} />
              {adapter.descriptor && <span className="mono muted conn-descriptor">{adapter.descriptor}</span>}
            </div>
            {/* The reason, printed: the desktop keeps it in a tooltip, and a
                touch screen has none. */}
            {detail && <div className="conn-detail">{detail}</div>}
          </>
        ) : (
          <div className="muted">The diagnostic core has not answered.</div>
        )}
      </section>

      <section className="conn-section">
        <h3>Assistant</h3>
        {agent?.ready ? (
          <div className="conn-line">
            <span className="dot ready" />
            <span>
              Ready: {agent.provider?.label ?? "model"}
              {agent.provider?.model && <span className="mono muted"> ({agent.provider.model})</span>}
            </span>
          </div>
        ) : (
          <>
            <div className="conn-line">
              <span className="dot failed" />
              <span>AI is not set up</span>
            </div>
            <div className="conn-detail">
              Only the report and Ask need it. Add one in App settings.
            </div>
          </>
        )}
        <button className="conn-wide" onClick={() => { onClose(); onOpenSettings(); }}>
          Open App settings
        </button>
      </section>

      <section className="conn-section">
        <h3>Explanations</h3>
        <ExplainToggle />
        <div className="muted conn-note">
          Easy is plain language. Advanced adds identifiers, raw bytes and where each value came from.
        </div>
      </section>

      {connected && (
        <section className="conn-section conn-actions">
          <button className="conn-wide" onClick={() => { onClose(); onRescan(); }} disabled={!!busy}>
            Rescan for modules
          </button>
          {/* Last and apart: it ends the session. Everything read so far is
              already stored and stays under Sessions. */}
          <button className="danger conn-wide" onClick={() => { onClose(); onDisconnect(); }} disabled={!!busy}>
            Disconnect
          </button>
          {busy && <div className="muted conn-note">Waiting for: {busy}.</div>}
        </section>
      )}
    </Sheet>
  );
}
