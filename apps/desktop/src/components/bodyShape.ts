// Which of the four outlines a car is drawn as, from the body NHTSA files it
// under. Null when it was not looked up or is none of them, and the picture
// then starts on whatever was picked last.

import type { BodyShape } from "../hologram/vehicles";

export function shapeFor(body: string | null | undefined): BodyShape | undefined {
  const b = body?.toLowerCase() ?? "";
  if (/pickup|truck/.test(b)) return "truck";
  // Before "van" and "utility": a minivan is a van, an SUV is filed with MPVs.
  if (/\bvan|minivan/.test(b)) return "van";
  if (/suv|utility|mpv/.test(b)) return "suv";
  if (/sedan|coupe|hatchback|wagon|convertible|roadster/.test(b)) return "car";
  return undefined;
}
