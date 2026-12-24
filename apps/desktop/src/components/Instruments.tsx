import type { DashTile } from "../api/types";

const paths: Record<string, string> = {
  scan:"M3 9V4h5m8 0h5v5m0 6v5h-5m-8 0H3v-5M5 12h14",
  camera: "M3 7h4l2-3h6l2 3h4v13H3zM16 13a4 4 0 1 1-8 0 4 4 0 1 1 8 0",
  spark:"M10 3q0 9-8 9 8 0 8 9 0-9 8-9-8 0-8-9M19 2v6m-3-3h6",
  chip:"M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3",
  link:"M9 15l6-6M7 10l-3 3a5 5 0 0 0 7 7l3-3M10 7l3-3a5 5 0 0 1 7 7l-3 3",
  download:"M12 3v12m-5-5 5 5 5-5M4 16v5h16v-5",
  trend: "M2 16l5-6 5 4 6-9 4 3",
  rpm: "M3 18a10 10 0 1 1 18 0 M12 14l5-6 M5 10l2 1 M12 5v2 M11 14a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
  car: "M3 10l2-6h14l2 6 1 2v7h-3v-2H5v2H2v-7zM3 10h18M5 13h2m10 0h2",
  speed: "M3 10l2-6h14l2 6 1 2v7h-3v-2H5v2H2v-7zM3 10h18M5 13h2m10 0h2",
  temp: "M9 13V5a3 3 0 0 1 6 0v8a5 5 0 1 1-6 0 M12 9v8 M18 5h3m-3 4h2",
  engine: "M2 9v8m0-4h3m0-5v10h4l2 2h7v-5l4 2V9l-4 2V8h-3l-2-2H9L7 8zM8 3h7m-4 0v3",
  alert: "M12 3L1.8 21h20.4zM12 10v4m0 3v.1",
  phone: "M7 2h10q2 0 2 2v16q0 2-2 2H7q-2 0-2-2V4q0-2 2-2M11 18h2",
  back: "M20 12H4m7-7-7 7 7 7",
  reply: "M9 5L3 11l6 6M3 11h11q7 0 7 8",
  edit: "M4 20l1-5L16 4l4 4L9 19zM13 7l4 4",
  copy: "M9 9h12v12H9zM5 15H3V3h12v2",
  refresh: "M20 4v6h-6M20 10a8.5 8.5 0 1 0-.6 6",
  gear: "M10 2h4l1 3 3 1 3-1 2 4-3 2v2l3 2-2 4-3-1-3 1-1 3h-4l-1-3-3-1-3 1-2-4 3-2v-2L1 9l2-4 3 1 3-1zM16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0",
  grid: "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
  plus: "M12 4v16M4 12h16",
  up: "M6 15l6-6 6 6",
  down: "M6 9l6 6 6-6",
  next: "M9 6l6 6-6 6",
  check: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M7 12l3 3 7-7",
  bolt: "M13 2L4 14h7l-1 8 10-13h-8z",
  clock: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 6v6l4 2",
  bt: "M5 6l13 12-6 4V2l6 4L5 18",
  pause: "M8 5v14m8-14v14",
  play: "M6 4l13 8-13 8z",
  record: "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0",
  ask: "M3 4h18v13H9l-6 4zM7 9h10M7 13h5",
  fuel: "M3 21h12M5 20V3h9v17M5 10h9m0 3h3v4a2 2 0 0 0 4 0V8l-4-4",
  garage: "M3 20V8l9-5 9 5v12M7 20V10h10v10M7 14h10M7 18h10",
  features: "M3 6h4m4 0h10M3 12h10m4 0h4M3 18h5m4 0h9M7 4h4v4H7zM13 10h4v4h-4zM8 16h4v4H8z",
  trash: "M4 6h16M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7m4-7v7",
};

/** A glyph's outline on its 24 by 24 grid, for drawing it somewhere else. */
export function glyphPath(name: string): string {
  return paths[name] ?? paths.rpm;
}

export function Glyph({ name, size = 22 }: { name: string; size?: number }) {
  return (
    <svg
      aria-hidden="true"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={paths[name] ?? paths.rpm} />
    </svg>
  );
}

export const colors = ["#50d6ff", "#48e4bb", "#ffae46", "#b29aff", "#ff90bd", "#eef7ff"];
export function instrument(signal: string): [string, string, number | null] {
  if (signal.includes("temp")) return ["temp", colors[0], 130];
  if (signal.includes("rpm")) return ["rpm", colors[0], 8000];
  if (signal.includes("speed")) return ["speed", colors[1], 200];
  if (signal.includes("volt")) return ["bolt", colors[3], 18];
  if (signal.includes("fuel")) return ["fuel", colors[1], null];
  return ["engine", colors[2], null];
}

// All comparisons and storage stay in the decoder's native unit.
export function scale(unit?: string | null, us?: boolean) {
  const [factor, offset, label]: [number, number, string] =
    us && (unit === "degC" || unit === "°C")
      ? [1.8, 32, "°F"]
      : us && unit === "km/h"
        ? [1 / 1.609344, 0, "mph"]
        : us && unit === "km"
          ? [1 / 1.609344, 0, "mi"]
        : us && unit === "kPa"
          ? [1 / 6.894757, 0, "psi"]
          : [1, 0, unit === "degC" ? "°C" : (unit ?? "")];
  return {
    label,
    show: (n: number) => +(n * factor + offset).toFixed(2),
    raw: (n: number) => (n - offset) / factor,
  };
}

export function Dial({ tile, fraction, warn }: { tile: DashTile; fraction: number | null; warn?: boolean }) {
  const [name, tint] = instrument(tile.signal);
  const p = fraction == null ? 0 : Math.min(1, Math.max(0, fraction));
  return (
    <svg
      className="instrument"
      viewBox="0 0 116 110"
      aria-hidden="true"
      style={{ color: warn ? "#ff716c" : tile.color || tint }}
    >
      <circle cx="58" cy="56" r="53" fill="#07121f" stroke="#22394f" />
      <g transform="rotate(140 58 56)" fill="none" strokeWidth="4.5" strokeLinecap="round">
        <circle cx="58" cy="56" r="47" pathLength="360" stroke="#22384c" strokeDasharray="260 360" />
        {fraction != null && (
          <circle
            className="arc"
            cx="58"
            cy="56"
            r="47"
            pathLength="360"
            stroke="currentColor"
            strokeDasharray={p * 260 + " 360"}
          />
        )}
      </g>
      {Array.from({ length: 33 }, (_, i) => (
        <path
          key={i}
          transform={"rotate(" + (-130 + (i * 260) / 32) + " 58 56)"}
          d={i % 4 ? "M58 14v3" : "M58 14v6"}
          stroke={i / 32 <= p ? "currentColor" : "#45596d"}
        />
      ))}
      <g transform="translate(40 38)">
        <Glyph name={name} size={36} />
      </g>
      {fraction != null && (
        <path d="M54 13h8l-4 8z" fill="white" transform={"rotate(" + (-130 + p * 260) + " 58 56)"} />
      )}
    </svg>
  );
}
