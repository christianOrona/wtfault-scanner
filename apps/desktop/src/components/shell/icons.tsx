// Bottom-bar icons. Inline SVG so the app ships no icon font and fetches
// nothing; drawn in currentColor so the selected state is just a colour change.

import type { PhoneDest } from "./tabs";

const common = {
  width: 24,
  height: 24,
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.8,
  strokeLinecap: "round" as const,
  strokeLinejoin: "round" as const,
  "aria-hidden": true,
};

export function NavIcon({ dest }: { dest: PhoneDest }) {
  switch (dest) {
    case "check":
      // A clipboard with a tick: the report.
      return (
        <svg {...common}>
          <rect x="5" y="4" width="14" height="17" rx="2" />
          <path d="M9 4h6v3H9z" />
          <path d="M8.5 13.5l2.5 2.5 4.5-5" />
        </svg>
      );
    case "codes":
      // A warning triangle: what is wrong.
      return (
        <svg {...common}>
          <path d="M12 3.5l9.5 16.5h-19z" />
          <path d="M12 10v4.5" />
          <path d="M12 17.3v.2" />
        </svg>
      );
    case "live":
      // A trace: something moving.
      return (
        <svg {...common}>
          <path d="M2.5 12h4l2.5-6 4 12 2.5-6h6" />
        </svg>
      );
    case "ask":
      // A speech bubble.
      return (
        <svg {...common}>
          <path d="M4 5h16v11H10l-4.5 3.5V16H4z" />
        </svg>
      );
    case "more":
      return (
        <svg {...common}>
          <path d="M4 7h16" />
          <path d="M4 12h16" />
          <path d="M4 17h16" />
        </svg>
      );
  }
}
