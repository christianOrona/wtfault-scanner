import { useEffect, useRef, type ReactNode } from "react";
import appIcon from "../../assets/icon.png";
import { Glyph } from "../Instruments";
import { NEEDS_CAR, type Tab } from "./tabs";

export const pages: Record<Tab, [string, string, string, string]> = {
  inspect: [
    "Inspect",
    "scan",
    "cyan",
    "Check the whole car and see what matters first.",
  ],
  ask: [
    "Ask your mechanic",
    "spark",
    "purple",
    "Ask about this vehicle, its readings and its fault history.",
  ],
  codes: [
    "Fault codes",
    "engine",
    "amber",
    "Review stored codes and the conditions when they were recorded.",
  ],
  fullscan: [
    "Full scan",
    "grid",
    "cyan",
    "Check every responding module for stored faults.",
  ],
  live: [
    "Live data",
    "rpm",
    "mint",
    "Watch signals and compare readings over time.",
  ],
  tests: [
    "Guided tests",
    "trend",
    "purple",
    "Follow each test's setup and compare measured results.",
  ],
  garage: [
    "Garage",
    "garage",
    "cyan",
    "Vehicles, saved visits and learned profiles.",
  ],
  features: [
    "Vehicle settings",
    "features",
    "amber",
    "Explore the settings supported by this vehicle.",
  ],
  adapter: [
    "Adapter",
    "bt",
    "mint",
    "Connection health, capabilities and performance.",
  ],
  recorder: [
    "Flight recorder",
    "record",
    "coral",
    "Inspect requests, responses and timing on the diagnostic link.",
  ],
  sessions: [
    "Sessions",
    "clock",
    "purple",
    "Review past scans, compare visits and export records.",
  ],
  settings: [
    "Settings",
    "gear",
    "cyan",
    "Manage model providers, preferences and vehicle profiles.",
  ],
};
const groups: [string, Tab[]][] = [
  ["Diagnostics", ["inspect", "ask", "codes", "fullscan", "live", "tests"]],
  ["Vehicle", ["garage", "features", "adapter"]],
  ["History", ["recorder", "sessions"]],
];

export function DesktopRail({
  active,
  connected,
  version,
  pick,
  count,
  asking = 0,
}: {
  active: Tab;
  connected: boolean;
  version?: string;
  pick: (tab: Tab) => void;
  count: number | null;
  /** Questions about facts that only the person can settle. */
  asking?: number;
}) {
  function link(key: Tab) {
    const [label, glyph, tint, hint] = pages[key];
    const blocked = !connected && NEEDS_CAR.has(key);
    return (
      <button
        key={key}
        className={"rail-item " + tint}
        aria-current={active === key ? "page" : undefined}
        aria-label={label}
        title={blocked ? "Connect a vehicle to use " + label : hint}
        disabled={blocked}
        onClick={() => pick(key)}
      >
        <Glyph name={glyph} size={21} />
        <span>{label}</span>
        {key === "codes" && !!count && (
          <b title="Distinct codes at last read">{count}</b>
        )}
        {key === "garage" && asking > 0 && (
          <b title="Facts that contradict each other, for you to settle">{asking}</b>
        )}
      </button>
    );
  }
  return (
    <nav className="desk-rail" aria-label="Destinations">
      <div className="desk-brand">
        <img src={appIcon} alt="" />
        <div>
          WT<span>Fault</span>
          <small>Scanner</small>
        </div>
      </div>
      <div className="rail-groups">
        {groups.map(([label, keys]) => (
          <div key={label}>
            <h2>{label}</h2>
            {keys.map(link)}
          </div>
        ))}
      </div>
      <div className="rail-bottom">
        {link("settings")}
        <small>
          <span className={"dot " + (version ? "ready" : "busy")} />
          {version ? "Core online · v" + version : "Starting core"}
        </small>
      </div>
    </nav>
  );
}

export function PageHeading({
  tab,
  children,
  detail,
}: {
  tab: Tab;
  children?: ReactNode;
  detail?: string;
}) {
  const [name, glyph, tint, hint] = pages[tab];
  return (
    <div className={"desk-heading " + tint}>
      <div className="desk-head-title">
        {!["inspect", "codes", "live"].includes(tab) && (
          <span className="desk-icon">
            <Glyph name={glyph} size={28} />
          </span>
        )}
        <div>
          <h1>{tab === "inspect" ? "Inspection" : name}</h1>
          <p>{detail ?? hint}</p>
        </div>
      </div>
      {children}
    </div>
  );
}

export function DesktopDialog({
  title,
  close,
  children,
}: {
  title: string;
  close: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const node = ref.current!;
    node.showModal();
    return () => node.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={title}
      className="desk-dialog"
      onCancel={close}
      onClick={(e) => {
        if (e.target === ref.current) close();
      }}
    >
      <div>
        <div className="desk-between">
          <h2>{title}</h2>
          <button onClick={close}>Close</button>
        </div>
        {children}
      </div>
    </dialog>
  );
}
