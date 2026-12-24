// Keeping this device and the person's others in step, through a folder in
// their own Google Drive.
//
// Optional, and off until somebody connects. One main action at a time: set
// it up, connect, finish signing in, or sync now, whichever comes next.

import { useCallback, useEffect, useRef, useState } from "react";
import { api, describeError } from "../api/client";
import type { SyncReport, SyncStatus } from "../api/types";
import { askingChanged } from "../hooks/useAsking";
import { useIsPhone } from "../hooks/useIsPhone";
import { dateTime } from "./CompareSessions";
import { ExternalLink } from "./ExternalLink";
import { Glyph } from "./Instruments";
import { ActionMenu, Disclosure, Hint } from "./phone";
import { Spinner } from "./primitives";

/** While something is happening, and while nothing is. */
const BUSY_MS = 1000;
const IDLE_MS = 20_000;

const SENT =
  "Everything the app has recorded: what it learned about each car, checkups, names, dashboards, " +
  "as-built files, and every scan and drive, VINs included. It goes to your own Google Drive and " +
  "nowhere else. Google stores it like any file of yours. API keys and passwords are never sent. " +
  "The app can only see files it made, not the rest of your Drive.";

export function SyncSection({ phone }: { phone: boolean }) {
  return (
    <div className="section agent-voice" style={{ marginTop: 26 }}>
      {phone ? (
        <h2 className="settings-group-title">Your devices</h2>
      ) : (
        <h2><span className="desktop-only"><Glyph name="refresh" size={19} /></span>Your devices</h2>
      )}
      <SyncCard />
    </div>
  );
}

function outcome(r: SyncReport): string {
  const got = [
    r.vehicles_received > 0 && `${r.vehicles_received} new car${r.vehicles_received === 1 ? "" : "s"}`,
    r.facts_received > 0 && `${r.facts_received} fact${r.facts_received === 1 ? "" : "s"}`,
    r.chats_received > 0 && `${r.chats_received} chat${r.chats_received === 1 ? "" : "s"}`,
    r.sessions_received > 0 && `${r.sessions_received} recording${r.sessions_received === 1 ? "" : "s"}`,
  ].filter(Boolean);
  const parts = [];
  if (got.length) parts.push(`Received ${got.join(", ")}.`);
  if (r.sessions_sent > 0) parts.push(`Sent ${r.sessions_sent} recording${r.sessions_sent === 1 ? "" : "s"}.`);
  if (r.recordings_waiting > 0) parts.push(`${r.recordings_waiting} recording${r.recordings_waiting === 1 ? "" : "s"} waiting for Wi-Fi.`);
  if (!parts.length) parts.push(r.stopped ? "Stopped early. The rest follows next time." : "Everything is up to date.");
  return parts.join(" ");
}

function SyncCard() {
  const [s, setS] = useState<SyncStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const wasBusy = useRef(false);

  const take = useCallback((next: SyncStatus) => {
    setS(next);
    const now = next.running || next.reconciling;
    // Something may have come in that needs the person.
    if (wasBusy.current && !now) askingChanged();
    wasBusy.current = now;
  }, []);

  const active = !!s && (s.running || s.reconciling || !!s.sign_in);
  useEffect(() => {
    let stale = false;
    const ask = () => api.sync().then((r) => { if (!stale) take(r); }).catch(() => {});
    void ask();
    const timer = window.setInterval(() => void ask(), active ? BUSY_MS : IDLE_MS);
    return () => { stale = true; window.clearInterval(timer); };
  }, [active, take]);

  async function act(work: () => Promise<SyncStatus>): Promise<boolean> {
    setBusy(true);
    setError(null);
    try {
      take(await work());
      return true;
    } catch (e) {
      setError(describeError(e).message);
      return false;
    } finally {
      setBusy(false);
    }
  }

  if (!s) return <div className="card"><Spinner label="Checking" /></div>;

  const problem = error ?? s.sign_in_problem;
  return (
    <div className="card sync-card">
      <div style={{ fontWeight: 500 }}>
        Share what you know between devices
        <Hint label="What is sent">{SENT}</Hint>
      </div>
      {s.sign_in ? (
        <SignIn s={s} busy={busy} onCancel={() => void act(api.syncCancelConnect)} />
      ) : !s.available ? (
        <NotSetUp s={s} busy={busy} act={act} />
      ) : !s.connected || s.needs_sign_in ? (
        <>
          <div className="explain">
            {s.needs_sign_in
              ? "Google no longer accepts this sign-in. Connect again to carry on; nothing was lost."
              : "Your phone and computer end up knowing the same about every car, through a WTFault folder in your own Google Drive. It includes VINs, every recording and your chats with your mechanic."}
          </div>
          <button className="primary" style={{ marginTop: 10 }} disabled={busy} onClick={() => void act(api.syncConnect)}>
            {busy ? <Spinner label="Asking Google" /> : s.needs_sign_in ? "Connect again" : "Connect Google Drive"}
          </button>
        </>
      ) : (
        <Connected s={s} busy={busy} act={act} />
      )}
      {problem && (
        <div className="banner serious" style={{ marginTop: 10, marginBottom: 0 }}><span>{problem}</span></div>
      )}
      {(s.connected || (s.available && s.client_source === "settings")) && !s.sign_in && (
        <Disclosure summary="Sync options" className="settings-disclosure">
          <Options s={s} busy={busy} act={act} />
        </Disclosure>
      )}
    </div>
  );
}

type Act = (work: () => Promise<SyncStatus>) => Promise<boolean>;

/** The code to type in at Google. Shown as large as it can be, because it is
 *  read off one screen and typed into another. */
function SignIn({ s, busy, onCancel }: { s: SyncStatus; busy: boolean; onCancel: () => void }) {
  const [copied, setCopied] = useState<"yes" | "no" | null>(null);
  const { code, url, seconds_left } = s.sign_in!;
  return (
    <div className="sync-sign-in">
      <ol>
        <li>
          Copy this code:
          <div className="sync-code mono" aria-label="Code">{code}</div>
          <button
            onClick={() =>
              void navigator.clipboard
                .writeText(code)
                .then(() => setCopied("yes"))
                .catch(() => setCopied("no"))
            }
          >
            {copied === "yes" ? "Copied" : "Copy code"}
          </button>
          {copied === "no" && <span className="faint"> Could not copy it. Type it in instead.</span>}
        </li>
        <li>
          Open Google and enter it: <ExternalLink href={url} label={url.replace(/^https?:\/\//, "")} />
        </li>
        <li>Tick the box for the WTFault files, then allow it. This page notices by itself.</li>
      </ol>
      <div className="row" style={{ gap: 8 }}>
        <Spinner label={`Waiting for you (${Math.max(1, Math.ceil(seconds_left / 60))} min left)`} />
        <button onClick={onCancel} disabled={busy}>Cancel</button>
      </div>
    </div>
  );
}

function Connected({ s, busy, act }: { s: SyncStatus; busy: boolean; act: Act }) {
  const [leaving, setLeaving] = useState(false);
  const ended = s.last?.ended;
  const done = ended && "done" in ended ? ended.done : null;
  const failed = ended && "failed" in ended ? ended.failed.why : null;
  const others = s.devices.filter((d) => !d.this_one).map((d) => d.name);
  return (
    <>
      <div className="explain">
        Connected to {s.account}.{" "}
        {s.last_good ? `Last synced ${dateTime(s.last_good)}.` : "Not synced yet."}{" "}
        {others.length > 0 ? `Shares with ${others.join(", ")}.` : "Connect your other device to the same account."}
      </div>
      {done && !s.running && <div className="sync-outcome">{outcome(done)}</div>}
      {s.reconciled && s.reconciled.asking > 0 && !s.reconciling && (
        <div className="banner caution" style={{ marginTop: 10, marginBottom: 0 }}>
          <span>Some facts contradict each other. Decide which is right in the Garage.</span>
        </div>
      )}
      {failed && !s.running && (
        <div className="banner caution" style={{ marginTop: 10, marginBottom: 0 }}><span>{failed}</span></div>
      )}
      {done && done.problems.length > 0 && (
        <Disclosure summary={`${done.problems.length} file${done.problems.length === 1 ? "" : "s"} left out`} className="settings-disclosure">
          {done.problems.map((p) => (
            <div className="faint" key={p.file}><span className="mono">{p.file}</span>: {p.why}</div>
          ))}
        </Disclosure>
      )}
      {leaving ? (
        <div style={{ marginTop: 10 }}>
          <div className="explain">
            This device stops syncing. Everything stays on it and in your Drive, and your other
            devices carry on.
          </div>
          <div className="row" style={{ gap: 8, marginTop: 8 }}>
            <button disabled={busy} onClick={() => void act(api.syncDisconnect).then(() => setLeaving(false))}>
              Disconnect this device
            </button>
            <button onClick={() => setLeaving(false)}>Cancel</button>
          </div>
        </div>
      ) : (
        <div className="row sync-actions" style={{ gap: 8, marginTop: 10 }}>
          <button className="primary" disabled={busy || s.running} onClick={() => void act(api.syncNow)}>
            {s.running ? <Spinner label="Syncing" /> : "Sync now"}
          </button>
          <ActionMenu
            title="Sync"
            items={[{ label: "Disconnect this device", detail: "Nothing is deleted.", onSelect: () => setLeaving(true), danger: true }]}
          />
          {s.reconciling && <Spinner label="The AI is comparing facts" />}
        </div>
      )}
    </>
  );
}

function NotSetUp({ s, busy, act }: { s: SyncStatus; busy: boolean; act: Act }) {
  return (
    <>
      <div className="explain">
        This version was built without the details Google needs, so there is nothing to connect to
        yet. If you have a Google Cloud client of your own, add it here.
      </div>
      <Disclosure summary="Add a Google client" className="settings-disclosure">
        <ClientForm s={s} busy={busy} act={act} />
      </Disclosure>
    </>
  );
}

function ClientForm({ s, busy, act }: { s: SyncStatus; busy: boolean; act: Act }) {
  const [id, setId] = useState(s.client_id ?? "");
  const [secret, setSecret] = useState("");
  return (
    <div>
      <div className="explain">
        From console.cloud.google.com: a client of type "TVs and Limited Input devices". The steps
        are in docs/SYNC.md. Use the same one on every device, or they will not see each other's
        files.
      </div>
      <div className="field" style={{ marginTop: 10 }}>
        <label htmlFor="sync-client-id">Client ID</label>
        <input id="sync-client-id" value={id} autoCapitalize="none" autoCorrect="off" spellCheck={false}
          placeholder="….apps.googleusercontent.com" onChange={(e) => setId(e.target.value)} />
      </div>
      <div className="field" style={{ marginTop: 10 }}>
        <label htmlFor="sync-client-secret">Client secret</label>
        <input id="sync-client-secret" type="password" value={secret} autoComplete="off"
          placeholder={s.client_source === "settings" ? "Saved. Type a new one to replace it" : ""}
          onChange={(e) => setSecret(e.target.value)} />
      </div>
      <div className="row" style={{ gap: 8, marginTop: 10 }}>
        <button className="primary" disabled={busy || !id.trim()}
          onClick={() => void act(() => api.setSync({ client_id: id.trim(), client_secret: secret.trim() })).then((ok) => ok && setSecret(""))}>
          Save
        </button>
        {s.client_id && (
          <button disabled={busy} onClick={() => void act(() => api.setSync({ client_id: "" })).then((ok) => ok && setId(""))}>
            Remove
          </button>
        )}
      </div>
    </div>
  );
}

function Options({ s, busy, act }: { s: SyncStatus; busy: boolean; act: Act }) {
  const [name, setName] = useState(s.device_name);
  const phone = useIsPhone();
  const toggle = (label: string, help: string, on: boolean, set: (on: boolean) => Promise<SyncStatus>) => (
    <div className="sync-option">
      <label className="row" style={{ gap: 8 }}>
        <input type="checkbox" checked={on} disabled={busy} onChange={(e) => void act(() => set(e.target.checked))} />
        {label}
      </label>
      <div className="explain">{help}</div>
    </div>
  );
  return (
    <div>
      {s.connected ? (
        <>
          <div className="field">
            <label htmlFor="sync-device-name">This device is called</label>
            <div className="row" style={{ gap: 8 }}>
              <input id="sync-device-name" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
              <button disabled={busy || name.trim() === s.device_name} onClick={() => void act(() => api.setSync({ device_name: name }))}>
                Save
              </button>
            </div>
          </div>
          {toggle("Sync by itself", "When the app opens, after a visit to a car, and every 15 minutes. Never while a car is connected.",
            !s.only_when_asked, (on) => api.setSync({ only_when_asked: !on }))}
          {toggle("Let the AI sort out facts that differ", "Your AI model gets the facts, without the VIN. It can only say how they fit together, and you can undo it. Real contradictions are always yours to decide.",
            s.reconcile, (on) => api.setSync({ reconcile: on }))}
          {/* A computer's connection is not metered, as far as the app can tell. */}
          {phone && toggle("Send recordings over mobile data", "Off, recordings wait for Wi-Fi. What was learned is small and always goes.",
            s.recordings_on_mobile_data, (on) => api.setSync({ recordings_on_mobile_data: on }))}
          <div className="explain">
            To take the app's access away from every device at once, use this page:{" "}
            <ExternalLink href={s.manage_url} label="Google account connections" />
          </div>
        </>
      ) : (
        <ClientForm s={s} busy={busy} act={act} />
      )}
    </div>
  );
}
