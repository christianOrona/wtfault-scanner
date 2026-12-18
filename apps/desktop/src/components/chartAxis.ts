/**
 * The vertical range a trend chart should show for these readings.
 *
 * Headroom keeps the trace off the frame edge, but it must not invent values.
 * Padding below a series that never goes negative put a negative number on the
 * axis: slowing to a stop on 2026-12-16, the speed chart's bottom label read
 * about -15, and a truck sitting at 0 km/h showed -1 to 1. A reading that is
 * never below zero now gets an axis that starts at zero at the lowest.
 */
export function axisFor(ys: number[]): { min: number; max: number } {
  let min = Math.min(...ys);
  let max = Math.max(...ys);
  const floor = min >= 0 ? 0 : -Infinity;
  if (min === max) {
    // A flat series still deserves a readable band rather than a divide by zero.
    const half = Math.max(1, Math.abs(min) * 0.1);
    min -= half;
    max += half;
  } else {
    const pad = (max - min) * 0.12;
    min -= pad;
    max += pad;
  }
  if (min < floor) {
    // Keep the band as tall as it was, all of it above the floor.
    max += floor - min;
    min = floor;
  }
  return { min, max };
}
