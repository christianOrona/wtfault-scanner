// The screens of the app, and how a phone groups them.
//
// `Tab` stays the one source of truth for what is on screen, on both layouts.
// The desktop shows all twelve in a rail; a phone has room for five thumbs, so
// it folds them into five destinations and puts the rest behind More. Nothing
// here owns state: a destination is only ever worked out from the tab.

export type Tab =
  | "inspect" | "ask" | "codes" | "fullscan" | "live" | "tests" | "features"
  | "adapter" | "recorder" | "garage" | "sessions" | "settings";

/**
 * The tab bar.
 *
 * `hint` is the one-line answer to "what is behind this word?", shown on hover
 * at either reading level. Navigation is the first thing a new user meets and
 * it was the one part of the screen with nothing explaining it — a row of nouns
 * with no way to find out which one holds what you want. On a phone, where
 * nothing hovers, the same line is printed under each row of the More screen.
 */
export const TABS: { id: Tab; label: string; hint: string }[] = [
  // The two agent tabs lead: the plain-English answer is the product, and the
  // instrument panes are the evidence behind it.
  { id: "inspect", label: "Inspect", hint: "Check the whole car and see what matters first." },
  { id: "ask", label: "Ask", hint: "Ask a question about this car in your own words." },
  { id: "codes", label: "Codes", hint: "Fault codes the car has stored, and what each one means." },
  { id: "fullscan", label: "Full scan", hint: "Ask every computer in the car for its faults, not just the emissions ones." },
  { id: "live", label: "Live data", hint: "Watch the car sensors move while the engine runs." },
  { id: "tests", label: "Guided tests", hint: "Put the car in a state, like warm idle or 2500 rpm, and measure it there." },
  { id: "features", label: "Settings on the car", hint: "Things this car can be configured to do, and how far this app can go." },
  { id: "adapter", label: "Adapter", hint: "The box plugged into the car: what it is and how it is doing." },
  { id: "recorder", label: "Flight recorder", hint: "Every question asked and every answer given, in order. The proof." },
  { id: "garage", label: "Garage", hint: "Every car you have connected to, each with its own visits and codes." },
  { id: "sessions", label: "Sessions", hint: "Past visits to this and other cars, saved so you can look again." },
  { id: "settings", label: "Settings", hint: "Which AI model to use, and how hard it should think." },
];

/** The five places the phone's bottom bar can take you. */
export type PhoneDest = "check" | "codes" | "live" | "ask" | "more";

export function destOf(tab: Tab): PhoneDest {
  switch (tab) {
    case "inspect": return "check";
    case "codes": case "fullscan": return "codes";
    case "live": case "tests": return "live";
    case "ask": return "ask";
    default: return "more";
  }
}

/** What the phone's app bar calls each screen.
 *
 * "Settings" becomes "App settings" because a phone puts it in the same list
 * as "Settings on the car", and two rows both called settings is a coin toss. */
export const PHONE_TITLE: Record<Tab, string> = {
  inspect: "Check",
  ask: "Ask",
  codes: "Codes",
  fullscan: "Codes",
  live: "Live",
  tests: "Live",
  features: "Settings on the car",
  adapter: "Adapter",
  recorder: "Flight recorder",
  garage: "Garage",
  sessions: "Sessions",
  settings: "App settings",
};

/** The rows of the More screen, in the order they are listed. */
export const MORE_TABS: Tab[] = ["garage", "features", "adapter", "recorder", "sessions", "settings"];

/** Screens that read from the car, so they have nothing to show offline. Ask is
 *  not one: it can look at a photo without a car. */
export const NEEDS_CAR: ReadonlySet<Tab> = new Set<Tab>([
  "inspect", "codes", "fullscan", "live", "tests", "features", "adapter", "recorder",
]);

export function hintOf(tab: Tab): string {
  return TABS.find((t) => t.id === tab)?.hint ?? "";
}
