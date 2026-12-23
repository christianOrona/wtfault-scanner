import { useState } from "react";
import { api } from "../api/client";

/**
 * A link out of the app.
 *
 * A webview is not a browser: `target="_blank"` can silently do nothing. The
 * first fallback was to copy the address, and that was worse than it sounds:
 * before copying, the webview asks whether `127.0.0.1` may use the clipboard,
 * so pressing "The author" produced a permission prompt about a number.
 *
 * So the core opens it, in the default browser, which is what a person
 * pressing a link expects. Where it cannot (a phone, or no browser to start),
 * the address is shown to be read and typed, and nothing asks for anything.
 */
export function ExternalLink({ href, label }: { href: string | null; label: string }) {
  const [state, setState] = useState<"idle" | "opened" | "failed">("idle");
  if (!href) {
    return <span className="faint">{label}: not set yet</span>;
  }

  const click = async (e: React.MouseEvent) => {
    e.preventDefault();
    try {
      await api.openLink(href);
      setState("opened");
    } catch {
      setState("failed");
    }
  };

  return (
    <a href={href} onClick={click} className="about-link" title={href}>
      {state === "opened" ? `${label}: opened in your browser` : null}
      {state === "failed" ? `${label}: ${href}` : null}
      {state === "idle" ? `${label} ↗` : null}
    </a>
  );
}
