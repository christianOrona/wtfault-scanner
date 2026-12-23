// Small shared pieces for the check screens: a labelled number, a row of them,
// and a card that folds to one line on a phone.
//
// The labelled number used to be written out three times, in three slightly
// different sizes, as a flex row that wrapped wherever it ran out of room. On a
// phone that put "Since codes cleared" alone on a second line under two
// numbers, which reads as a different group. A grid keeps them in step.

import type { CSSProperties, ReactNode } from "react";
import { useIsPhone } from "../hooks/useIsPhone";

/** A small uppercase label over a value. */
export function Stat({
  label,
  value,
  tone,
  size = 16,
}: {
  label: ReactNode;
  value: ReactNode;
  tone?: string;
  /** Desktop size of the value. The phone uses one size for all of them. */
  size?: number;
}) {
  return (
    <div className="pc-stat">
      <div
        className="faint pc-stat-label"
        style={{ fontSize: 11, textTransform: "uppercase", letterSpacing: "0.06em" }}
      >
        {label}
      </div>
      <div className="value-big pc-stat-value" style={{ fontSize: size, color: tone }}>
        {value}
      </div>
    </div>
  );
}

/**
 * A row of `Stat`s. On desktop exactly the wrapping row it always was; on a
 * phone a grid of `columns` equal columns, so the numbers line up.
 */
export function StatGrid({
  children,
  style,
  columns = 2,
}: {
  children: ReactNode;
  style?: CSSProperties;
  columns?: 2 | 3;
}) {
  return (
    <div className={`row pc-stat-grid pc-cols-${columns}`} style={style}>
      {children}
    </div>
  );
}

/**
 * One of the quick checks.
 *
 * Desktop: the card it always was, title and explanation on the left, its
 * button on the right, the result underneath.
 *
 * Phone: one tappable line, the title and what it found, that opens to the
 * rest. Four checks each a screen long made the home screen a scroll through
 * prose before the first button; folded, they are four lines and an answer on
 * each. The explanation and the button move inside, so nothing is lost.
 */
export function CheckCard({
  title,
  intro,
  action,
  summary,
  tone,
  defaultOpen = false,
  children,
}: {
  title: ReactNode;
  /** The sentence under the title. */
  intro: ReactNode;
  /** The card's own button. */
  action: ReactNode;
  /** One line saying what was found, for the folded row on a phone. */
  summary?: ReactNode;
  /** Colour of the summary: a CSS colour. */
  tone?: string;
  defaultOpen?: boolean;
  children?: ReactNode;
}) {
  const phone = useIsPhone();
  if (!phone) {
    return (
      <div className="card">
        <div className="row" style={{ justifyContent: "space-between" }}>
          <div>
            <strong>{title}</strong>
            <div className="faint">{intro}</div>
          </div>
          {action}
        </div>
        {children}
      </div>
    );
  }
  return (
    <details className="card pc-check" open={defaultOpen}>
      <summary className="pc-check-sum">
        <span className="pc-check-head">
          <span className="pc-check-title">{title}</span>
          {summary != null && (
            <span className="pc-check-line" style={{ color: tone }}>{summary}</span>
          )}
        </span>
        <span className="pc-check-chev" aria-hidden="true">›</span>
      </summary>
      <div className="pc-check-body">
        <div className="faint pc-check-intro">{intro}</div>
        <div className="pc-check-action">{action}</div>
        {children}
      </div>
    </details>
  );
}
