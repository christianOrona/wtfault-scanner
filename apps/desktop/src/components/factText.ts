// Words for what is known about a car.
//
// A subject is filed under a name like `module.ECU_7E8.calibration`. That is
// right for matching facts and wrong for a person, so it is said in words here
// and nowhere else.

import type { KnownFact } from "../api/types";

const FIXED: Record<string, string> = {
  "bus.secondary.modules": "How many computers answer",
  "bus.secondary.rate": "Speed of the second network",
  "bus.primary.protocol": "How the car talks to the adapter",
};

const MODULE: Record<string, (m: string) => string> = {
  identity: (m) => `What ${m} is`,
  calibration: (m) => `Software in ${m}`,
  supported_pids: (m) => `Readings ${m} offers`,
  write_gate: (m) => `Whether ${m} accepts changes`,
  "refuses.read_dtc": (m) => `Whether ${m} reports its faults`,
};

const words = (s: string) => s.replace(/[._]+/g, " ").trim();
const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** What a subject is about, for a person. */
export function subjectName(subject: string): string {
  if (FIXED[subject]) return FIXED[subject];
  const module = /^module\.([^.]+)\.(.+)$/.exec(subject);
  if (module) return MODULE[module[2]]?.(module[1].replace(/^ECU_/, "computer ")) ?? capital(words(subject));
  const feature = /^feature\.(.+?)(\.written)?$/.exec(subject);
  if (feature) return `${capital(words(feature[1]))}${feature[2] ? " (changed)" : ""}`;
  return capital(words(subject.replace(/^note\./, "")));
}

const day = (iso: string) => {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const thisYear = d.getFullYear() === new Date().getFullYear();
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric", year: thisYear ? undefined : "numeric" });
};

/** When and where a fact was seen, and whose word it is. */
export function factOrigin(f: KnownFact): string {
  const devices = [...new Set(f.sightings.map((s) => s.device).filter(Boolean))].join(" and ");
  const how = f.measured ? "Measured" : f.authority === "user_statement" ? "Typed in" : "From outside";
  return `${how} ${day(f.observed_at)}${devices ? ` · ${devices}` : ""}`;
}

export const OUTCOME: Record<string, string> = {
  ruled_out: "ruled out",
  established: "established",
  observed: "observed",
};

/** Who decided, for a line that starts with the reason. */
export const decidedBy = (by: string) => (by === "person" ? "you" : "AI");
