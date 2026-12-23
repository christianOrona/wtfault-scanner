// What "Ask your mechanic" says on the person's behalf.
//
// The Codes screen has already told them what a code means and where the part
// is. The next question is always "so what do I do?", and before this button
// it meant retyping the code into Ask. The message is written out in the chat
// as their own first line, so it has to read like something a person would
// send: the codes, what the car said about them, and then the question.
//
// Only what was read from the car goes in. The assistant has its own tools to
// read more, and the connection context names the vehicle; this is the part
// it cannot see, which is what the person was looking at when they asked.

import type { Dtc, DecodedValue, FreezeFrameData, ToolResult } from "../api/types";
import { formatScalar } from "./primitives";

const STATUS: Record<string, string> = {
  stored: "stored",
  confirmed: "confirmed",
  pending: "pending (seen once, not confirmed yet)",
  permanent: "permanent (stays until the car's own test passes)",
};

function status(s: string): string {
  return STATUS[s] ?? s;
}

function describe(d: Dtc): string {
  const meaning = d.description ?? (d.structural_summary ? `not in the catalog; decodes as ${d.structural_summary}` : "not in the catalog");
  const how = d.failure_type ? `; how it failed: ${d.failure_type}` : "";
  return `- ${d.code}, ${status(d.status)}: ${meaning}${how}`;
}

/**
 * Where the parts are, once per part. Three codes about one filter are one
 * filter, and saying where it is three times buries the codes.
 */
function placeLines(dtcs: Dtc[]): string[] {
  const places = new Map<string, { text: string; codes: string[] }>();
  for (const d of dtcs) {
    const text = d.part
      ? `${d.part.name}: ${d.part.find_it}`
      : d.region && d.region !== "unknown"
        ? `somewhere in the ${d.region.replace(/_/g, " ")}`
        : null;
    if (!text) continue;
    const key = d.part?.id ?? `zone:${d.region}`;
    const place = places.get(key) ?? { text, codes: [] };
    if (!place.codes.includes(d.code)) place.codes.push(d.code);
    places.set(key, place);
  }
  if (!places.size) return [];
  return [
    "",
    "Where the parts are:",
    ...[...places.values()].map((p) => (dtcs.length > 1 ? `- ${p.codes.join(", ")}: ${p.text}` : `- ${p.text}`)),
  ];
}

function frameLines(frame: ToolResult<FreezeFrameData>): string[] {
  if (!frame.success || !frame.data?.stored || !frame.values.length) return [];
  const head = frame.data.dtc ? `Freeze frame recorded with ${frame.data.dtc}:` : "Freeze frame:";
  const values = frame.values.slice(0, 12).map((v: DecodedValue) =>
    `- ${v.name}: ${formatScalar(v.value)}${v.unit ? ` ${v.unit}` : ""}`,
  );
  return ["", head, ...values];
}

/**
 * The first message of a chat about these codes.
 *
 * One code asks about that code; several ask about them together, because
 * three codes on one car are usually one problem and the person wants to know
 * which. `vehicle` is how the car is named on screen ("2019 Ford F-250"), or
 * null when it is not known.
 */
export function mechanicPrompt(
  dtcs: Dtc[],
  opts: { vehicle?: string | null; frame?: ToolResult<FreezeFrameData> | null } = {},
): string {
  const car = opts.vehicle ? `my ${opts.vehicle}` : "my car";
  const one = dtcs.length === 1;
  const lines = [
    one ? `${car[0]!.toUpperCase()}${car.slice(1)} has this code:` : `${car[0]!.toUpperCase()}${car.slice(1)} has these ${dtcs.length} codes:`,
    ...dtcs.map(describe),
    ...placeLines(dtcs),
    ...(opts.frame ? frameLines(opts.frame) : []),
    "",
    one
      ? "What is most likely causing it, is it safe to drive, and what should I check or fix first?"
      : "Are these one problem or several? What is most likely causing them, is it safe to drive, and what should I check or fix first?",
  ];
  return lines.join("\n");
}
