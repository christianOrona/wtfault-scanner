// Building blocks for the phone layout.
//
// Every one of these is safe on desktop: a sheet is still a sheet, a hint still
// opens on a click, and `PhoneActions` renders nothing at all. The phone rules
// live in styles/phone-base.css, inside the same max-width query as
// `useIsPhone`, so a desktop window only changes when it is made narrow.

import { useEffect, useId, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useBackHandler } from "../hooks/useBackHandler";
import { Glyph } from "./Instruments";
import { useIsPhone } from "../hooks/useIsPhone";

/**
 * A panel that slides up from the bottom of the screen, over what is there.
 *
 * For short side trips: picking a module, a list of secondary actions, the
 * detail behind a one-line notice. Never for a whole screen of work, and never
 * one on top of another. Always has a visible Close, and Back closes it.
 */
export function Sheet({
  open,
  onClose,
  title,
  children,
  footer,
  tall = false,
}: {
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  children: ReactNode;
  /** Pinned under the scrolling content, for the one action the sheet is for. */
  footer?: ReactNode;
  /** Take most of the screen height, for long lists. */
  tall?: boolean;
}) {
  const titleId = useId();
  useBackHandler(open, onClose);
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);
  if (!open) return null;
  // Rendered at the top of the document, not where it is used: a sheet opened
  // from inside the sticky action bar would otherwise inherit that bar's
  // stacking level and slide up underneath the bottom navigation.
  return createPortal(
    <div className="sheet-scrim" onClick={onClose}>
      <div
        className={`sheet${tall ? " sheet-tall" : ""}`}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="sheet-head">
          <span className="sheet-grip" aria-hidden="true" />
          <h2 id={titleId} className="sheet-title">{title}</h2>
          <button className="sheet-close" onClick={onClose} aria-label="Close">
            Close
          </button>
        </div>
        <div className="sheet-body">{children}</div>
        {footer && <div className="sheet-foot">{footer}</div>}
      </div>
    </div>,
    document.body,
  );
}

/**
 * The one main action of a screen, pinned above the bottom navigation where a
 * thumb reaches it. Phone only: on desktop it renders nothing, so a pane can
 * keep its header buttons for desktop and hide them on the phone.
 *
 * Put it as the last child of the pane's scrolling element. One primary
 * button, at most one quiet second one. Never a destructive action.
 */
export function PhoneActions({ children }: { children: ReactNode }) {
  const phone = useIsPhone();
  if (!phone) return null;
  return <div className="phone-actions">{children}</div>;
}

export type MenuItem = {
  label: string;
  onSelect: () => void;
  /** A short line under the label: what it does, where tooltips used to be. */
  detail?: string;
  danger?: boolean;
  disabled?: boolean;
  hidden?: boolean;
};

/**
 * A "More actions" button that opens a sheet listing the screen's secondary
 * actions as full-width rows. Where the second, third and fourth buttons of a
 * desktop header go on a phone. A destructive item goes last.
 */
export function ActionMenu({
  items,
  title = "More actions",
  label = "More",
}: {
  items: MenuItem[];
  title?: string;
  label?: string;
}) {
  const [open, setOpen] = useState(false);
  const shown = items.filter((i) => !i.hidden);
  if (!shown.length) return null;
  return (
    <>
      <button
        className="action-menu-button"
        aria-haspopup="dialog"
        aria-label={title}
        onClick={() => setOpen(true)}
      >
        <span aria-hidden="true">⋮</span> {label}
      </button>
      <Sheet open={open} onClose={() => setOpen(false)} title={title}>
        <div className="menu-list">
          {shown.map((i) => (
            <button
              key={i.label}
              className={`menu-row${i.danger ? " danger" : ""}`}
              disabled={i.disabled}
              onClick={() => { setOpen(false); i.onSelect(); }}
            >
              <span className="menu-label"><Glyph name={i.danger?"alert":/refresh|reload|again/i.test(i.label)?"refresh":/export|save/i.test(i.label)?"down":/frame|history/i.test(i.label)?"clock":"grid"} size={20}/> {i.label}</span>
              {i.detail && <span className="menu-detail">{i.detail}</span>}
            </button>
          ))}
        </div>
      </Sheet>
    </>
  );
}

/**
 * An ⓘ that shows its text when tapped. Touch screens never show a `title`
 * tooltip, so anything a tooltip was saying that matters goes here instead.
 */
export function Hint({ children, label = "What is this?" }: { children: ReactNode; label?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <span className="hint">
      <button
        className="hint-button"
        aria-expanded={open}
        aria-label={label}
        onClick={(e) => { e.stopPropagation(); setOpen((o) => !o); }}
      >
        ⓘ
      </button>
      {open && <span className="hint-text" role="note">{children}</span>}
    </span>
  );
}

/**
 * A disclosure with a summary row big enough to hit with a thumb. Use instead
 * of a bare `<details>` wherever a long explanation can wait.
 */
export function Disclosure({
  summary,
  children,
  defaultOpen = false,
  className,
}: {
  summary: ReactNode;
  children: ReactNode;
  defaultOpen?: boolean;
  className?: string;
}) {
  return (
    <details className={`disclosure${className ? ` ${className}` : ""}`} open={defaultOpen}>
      <summary>{summary}</summary>
      <div className="disclosure-body">{children}</div>
    </details>
  );
}
