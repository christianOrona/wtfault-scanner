import { Glyph } from "./Instruments";
// Model providers: add one, test it, choose which the agent uses.
//
// The key field is the sensitive part of this whole application, so two things
// are non-negotiable here: the stored key is never shown (the server only ever
// sends a hint like `sk-…mnop`), and how it is stored is stated on screen
// rather than buried in a README.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { api, describeError, type ProviderInput } from "../api/client";
import type { DetectedAgent, LocalAgentKind, LocalAgentsResponse, ProbeResult, ProfilesResponse, ProviderKindId, ProviderView, ProvidersResponse, ReportSettings, ScanPurpose, Tone, Health } from "../api/types";
import { LINKS, PRODUCT_NAME, TAGLINE } from "../branding";
import appIcon from "../assets/icon.png";
import { ProblemReportSection } from "./ProblemReport";
import { ErrorBanner, Spinner } from "./primitives";
import { ActionMenu, Disclosure, Hint, PhoneActions, Sheet } from "./phone";
import { useIsPhone } from "../hooks/useIsPhone";
import { useBackHandler } from "../hooks/useBackHandler";

/** Where a key lives, in three words. The full sentence is on the title. */
const KEY_SOURCE_LABEL: Record<ProviderView["key_source"], string> = {
  operating_system: "in the credential store",
  environment: "from the environment",
  plain_file: "in a plain text file",
  none: "",
};

const BLANK: ProviderInput = {
  kind: "ollama",
  label: "",
  base_url: "",
  model: "",
  api_key: "",
  speed: "quality",
  max_steps: null,
  context_tokens: null,
};

export function SettingsPane({
  onChanged,
  health,
}: {
  onChanged?: () => void;
  health?: Health | null;
}) {
  const [data, setData] = useState<ProvidersResponse | null>(null);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState<ProviderInput>(BLANK);
  const [probes, setProbes] = useState<Record<string, ProbeResult | "running">>({});
  const phone = useIsPhone();
  const paneRef = useRef<HTMLDivElement>(null);
  const [adding, setAdding] = useState(false);

  const load = useCallback(async () => {
    try {
      setData(await api.providers());
      setError(null);
    } catch (e) {
      setError(describeError(e));
    }
  }, []);

  useEffect(() => { void load(); }, [load]);

  const kinds = data?.kinds ?? [];
  const kindInfo = kinds.find((k) => k.id === draft.kind);
  // The server decides which endpoints can honour a speed setting, so the
  // control is never offered where it would quietly do nothing.
  const speedSupported = draft.kind === "ollama" || draft.kind === "anthropic";
  const isLocalAgent = draft.kind === "local_agent";

  function startAdd(kind: ProviderKindId) {
    const info = kinds.find((k) => k.id === kind);
    setEditing("new");
    setDraft({
      kind,
      label: info?.label ?? "",
      base_url: info?.default_base_url ?? "",
      model: info?.default_model ?? (kind === "anthropic" ? "claude-opus-5" : ""),
      api_key: "",
      speed: "quality",
      max_steps: null,
      context_tokens: null,
      local_agent: kind === "local_agent" ? "claude_code" : null,
    });
  }

  /** One tap from the list of agents found on this computer. */
  async function addLocalAgent(agent: DetectedAgent) {
    await act(() =>
      api.addProvider({
        kind: "local_agent",
        label: agent.label,
        model: "",
        local_agent: agent.kind,
        // Selected only when nothing else is set up, so adding a second
        // opinion never quietly swaps out the model already in use.
        select: !data?.providers.length,
      }),
    );
  }

  function startEdit(p: ProviderView) {
    setEditing(p.id);
    // No api_key: undefined means "leave the stored one alone". Prefilling a
    // placeholder would risk writing the placeholder back as the key.
    setDraft({
      kind: p.kind,
      label: p.label,
      base_url: p.base_url ?? "",
      model: p.model,
      speed: p.speed,
      max_steps: p.max_steps,
      context_tokens: p.context_tokens,
      local_agent: p.local_agent ?? null,
      executable: p.executable ?? "",
    });
  }

  async function save() {
    setBusy(true);
    setError(null);
    try {
      const body: ProviderInput = {
        ...draft,
        base_url: draft.base_url?.trim() ? draft.base_url.trim() : null,
        executable: draft.executable?.trim() ? draft.executable.trim() : null,
      };
      if (editing === "new") await api.addProvider({ ...body, select: true });
      else if (editing) await api.updateProvider(editing, body);
      setEditing(null);
      setDraft(BLANK);
      await load();
      onChanged?.();
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
    }
  }

  async function act(fn: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await fn();
      await load();
      onChanged?.();
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
    }
  }

  async function test(id: string) {
    setProbes((p) => ({ ...p, [id]: "running" }));
    try {
      const result = await api.testProvider(id);
      setProbes((p) => ({ ...p, [id]: result }));
    } catch (e) {
      const d = describeError(e);
      setProbes((p) => ({ ...p, [id]: { reachable: false, error: d } }));
    }
  }

  const canSave =
    !busy &&
    draft.label.trim() !== "" &&
    // A local agent with no model uses its CLI's own default.
    (isLocalAgent ? !!draft.local_agent : draft.model.trim() !== "") &&
    (draft.kind !== "openai_compatible" || !!draft.base_url?.trim()) &&
    // A kind that requires a key needs one, unless one is already stored.
    (!kinds.find((k) => k.id === draft.kind)?.requires_key ||
      !!draft.api_key?.trim() ||
      (editing !== "new" && !!data?.providers.find((p) => p.id === editing)?.has_key));

  const cancelEdit = useCallback(() => { setEditing(null); setDraft(BLANK); }, []);
  // On a phone the form is a screen of its own, so Back leaves it unsaved,
  // the same as Cancel.
  useBackHandler(phone && !!editing, cancelEdit);
  // ... and it opens at its top, wherever in the list Edit was pressed.
  useLayoutEffect(() => {
    if (phone && editing && paneRef.current) paneRef.current.scrollTop = 0;
  }, [phone, editing]);

  // The longer explanations under the form's fields. On a desktop they sit
  // under each field as they always have; on a phone they are one tap away
  // beside the label, so the form is a column of fields rather than of prose.
  const help = (text: ReactNode) =>
    phone ? null : <span className="faint">{text}</span>;
  const hint = (text: ReactNode) =>
    phone ? <Hint label="More about this">{text}</Hint> : null;

  const programHelp = (
    <>
      Only if it was not found: the full path to the program, such as{" "}
      <code>C:\Users\you\AppData\Roaming\npm\claude.cmd</code>.
    </>
  );
  const endpointHelp = (
    <>
      Use the machine&apos;s address, not <code>127.0.0.1</code>, when the model runs on
      another box.
    </>
  );
  const openRouterHelp = (
    <>
      <code>auto:free</code> is Automatic: the newest free model that can use the
      app&apos;s tools, moving to the next when one is busy. Press Test after saving to
      see the free models, then pick one here to always use that model instead.
    </>
  );
  const thinkingHelp = !speedSupported
    ? "Not available for this endpoint: there is no portable field for it, and guessing a vendor extension would fail differently on every server."
    : draft.kind === "ollama"
      ? "Fast turns off the model's reasoning phase (Qwen3 and similar). Much quicker, and it will miss things."
      : "Fast lowers the effort level. It does not disable thinking, which Anthropic warns can make a model describe a tool call instead of making one.";
  const stepsHelp =
    "How many turns the agent may take before it must report. Roughly 40 s per step on a local 8B model, well under a second on a hosted one. Fewer steps is faster and reads less of the vehicle; the last step is always reserved for writing the report.";
  const contextHelp = (
    <>
      How much of the conversation the model can see. This is the setting that
      decides whether it works at all — Ollama&apos;s own default of 4096 silently
      throws away most of an inspection, and the model then cannot finish. Bigger is
      safer but costs VRAM: too big and the model spills onto the CPU and every step
      gets slower than the last. Raise it if a scan stops early; lower it if each
      step is slow.
    </>
  );

  const form = editing && (
    <div className="card provider-form" style={{ borderColor: "var(--accent-dim)" }}>
      {phone && (
        <button className="pm-back" onClick={cancelEdit} disabled={busy}>‹ App settings</button>
      )}
      <h2 style={{ marginTop: 0, fontSize: 14 }}>
        {editing === "new" ? "New provider" : "Edit provider"}
      </h2>

      {phone && <ErrorBanner error={error} />}

      <div className="field">
        <label>Type</label>
        <select
          value={draft.kind}
          onChange={(e) => {
            const kind = e.target.value as ProviderKindId;
            const info = kinds.find((k) => k.id === kind);
            setDraft((d) => ({
              ...d,
              kind,
              base_url: info?.default_base_url ?? "",
              model: info?.default_model ?? d.model,
            }));
          }}
        >
          {/* A phone has no agent programs installed to run, so that kind is
              not offered there (unless it is the one being edited). */}
          {kinds
            .filter((k) => !phone || k.id !== "local_agent" || draft.kind === "local_agent")
            .map((k) => <option key={k.id} value={k.id}>{k.label}</option>)}
        </select>
        {kindInfo && <span className="faint">{kindInfo.help}</span>}
      </div>

      <div className="field">
        <label>Name</label>
        <input
          type="text"
          value={draft.label}
          placeholder="e.g. Jarvis (GPU box)"
          onChange={(e) => setDraft((d) => ({ ...d, label: e.target.value }))}
        />
      </div>

      {isLocalAgent && (
        <>
          <div className="field">
            <label>Agent</label>
            <select
              value={draft.local_agent ?? "claude_code"}
              onChange={(e) =>
                setDraft((d) => ({ ...d, local_agent: e.target.value as LocalAgentKind }))
              }
            >
              <option value="claude_code">Claude Code</option>
              <option value="codex">Codex</option>
              <option value="gemini">Gemini CLI</option>
            </select>
          </div>
          <div className="field">
            <label>Program (optional){hint(programHelp)}</label>
            <input
              type="text"
              value={draft.executable ?? ""}
              placeholder="found automatically"
              onChange={(e) => setDraft((d) => ({ ...d, executable: e.target.value }))}
            />
            {help(programHelp)}
          </div>
        </>
      )}

      {/* Endpoints with no reason to be overridden. */}
      {draft.kind !== "anthropic" && draft.kind !== "openrouter" && !isLocalAgent && (
        <div className="field">
          <label>Endpoint{draft.kind === "openai_compatible" ? "" : " (optional)"}{hint(endpointHelp)}</label>
          <input
            type="text"
            value={draft.base_url ?? ""}
            placeholder="http://192.168.1.207:11434"
            onChange={(e) => setDraft((d) => ({ ...d, base_url: e.target.value }))}
          />
          {help(endpointHelp)}
        </div>
      )}

      <div className="field">
        <label>Model{isLocalAgent ? " (optional)" : ""}{draft.kind === "openrouter" && hint(openRouterHelp)}</label>
        <input
          type="text"
          value={draft.model}
          list={draft.kind === "openrouter" ? "openrouter-models" : undefined}
          placeholder={
            isLocalAgent
              ? "blank uses the agent's default"
              : draft.kind === "anthropic"
                ? "claude-opus-5"
                : "qwen2.5:7b"
          }
          onChange={(e) => setDraft((d) => ({ ...d, model: e.target.value }))}
        />
        {draft.kind === "openrouter" && (
          <>
            {/* The free models the last Test found, offered as choices. */}
            <datalist id="openrouter-models">
              {openRouterModels(editing ? probes[editing] : undefined).map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
            {help(openRouterHelp)}
          </>
        )}
      </div>

      {(kindInfo?.requires_key || draft.kind === "openai_compatible") && !isLocalAgent && (
        <div className="field">
          <label>
            API key
            {kindInfo?.requires_key ? "" : " (leave blank if not needed)"}
          </label>
          <input
            type="password"
            value={draft.api_key ?? ""}
            placeholder={
              editing !== "new" && data?.providers.find((p) => p.id === editing)?.has_key
                ? "leave blank to keep the stored key"
                : draft.kind === "openrouter"
                  ? "sk-or-…"
                  : "sk-ant-…"
            }
            onChange={(e) => setDraft((d) => ({ ...d, api_key: e.target.value }))}
          />
          {kindInfo?.key_url && (
            <span className="faint">
              <ExternalLink href={kindInfo.key_url} label="Get a key" /> An OpenRouter key
              is free and needs no card.
            </span>
          )}
          {/* How the key is stored stays in plain sight on every screen
              size: it is the one sentence on this form somebody should not
              have to ask for. */}
          {data && (
            <span className="faint">
              {data.storage_note} The file itself is at <code className="settings-path">{data.settings_path}</code>.
            </span>
          )}
        </div>
      )}

      {/* The two speed levers. Both matter far more than they look: over
          99% of a local inspection is the model deliberating, not the
          adapter reading, so these are what decide whether a scan takes two
          minutes or ten. */}
      {!isLocalAgent && (
      <div className="field">
        <label>Thinking{hint(thinkingHelp)}</label>
        <div className="seg">
          <button
            aria-pressed={(draft.speed ?? "quality") === "quality"}
            onClick={() => setDraft((d) => ({ ...d, speed: "quality" }))}
            disabled={!speedSupported}
          >
            Full
          </button>
          <button
            aria-pressed={draft.speed === "fast"}
            onClick={() => setDraft((d) => ({ ...d, speed: "fast" }))}
            disabled={!speedSupported}
          >
            Fast
          </button>
        </div>
        {/* Why it is greyed out is said in words on a phone too, not only
            behind the ⓘ: a disabled control with no reason is a dead end. */}
        {phone && !speedSupported ? <span className="faint">Not available for this endpoint.</span> : help(thinkingHelp)}
      </div>
      )}

      <div className="field">
        <label>Step budget{hint(stepsHelp)}</label>
        <input
          type="number"
          className="fixed-width"
          min={2}
          max={40}
          value={draft.max_steps ?? ""}
          placeholder="14 (default)"
          style={{ width: 140 }}
          onChange={(e) =>
            setDraft((d) => ({
              ...d,
              max_steps: e.target.value === "" ? null : Number(e.target.value),
            }))
          }
        />
        {help(stepsHelp)}
      </div>

      {draft.kind === "ollama" && (
        <div className="field">
          <label>Context window{hint(contextHelp)}</label>
          <input
            type="number"
            className="fixed-width"
            min={2048}
            max={131072}
            step={2048}
            value={draft.context_tokens ?? ""}
            placeholder="16384 (default)"
            style={{ width: 160 }}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                context_tokens: e.target.value === "" ? null : Number(e.target.value),
              }))
            }
          />
          {help(contextHelp)}
        </div>
      )}

      {!phone && (
        <div className="row" style={{ justifyContent: "flex-end", marginTop: 12 }}>
          <button onClick={cancelEdit} disabled={busy}>
            Cancel
          </button>
          <button className="primary" onClick={() => void save()} disabled={!canSave}>
            {busy ? <Spinner label="Saving" /> : "Save"}
          </button>
        </div>
      )}
    </div>
  );

  // The form as a screen of its own on a phone. Below the list it opened
  // off-screen, under every provider card, and the Save button with it.
  if (phone && editing) {
    return (
      <div className="pane settings-pane" ref={paneRef}>
        {form}
        <PhoneActions>
          <button onClick={cancelEdit} disabled={busy}>Cancel</button>
          <button className="primary" onClick={() => void save()} disabled={!canSave}>
            {busy ? <Spinner label="Saving" /> : "Save"}
          </button>
        </PhoneActions>
      </div>
    );
  }

  const addable = kinds.filter((k) => k.id !== "local_agent");

  return (
    <div className="pane settings-pane" ref={paneRef}>
      {phone ? (
        <div className="row settings-group-head" style={{ justifyContent: "space-between" }}>
          <h2 className="settings-group-title">AI model</h2>
          {!!addable.length && (
            <button onClick={() => setAdding(true)} disabled={busy}>Add a model</button>
          )}
        </div>
      ) : (
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 12 }}>
        <strong className="desk-caption"><Glyph name="spark" size={19}/> Model providers</strong>
        {!editing && (
          <div className="row">
            {addable.map((k) => (
              <button key={k.id} onClick={() => startAdd(k.id)} disabled={busy}>
                <Glyph name="link" size={19}/> Add {k.label}
              </button>
            ))}
          </div>
        )}
      </div>
      )}

      {/* One button on a phone, and the choice of kind in a sheet: three
          "Add …" buttons side by side wrapped into a block of their own. */}
      <Sheet open={adding} onClose={() => setAdding(false)} title="Add a model">
        <div className="menu-list">
          {addable.map((k) => (
            <button
              key={k.id}
              className="menu-row"
              onClick={() => { setAdding(false); startAdd(k.id); }}
            >
              <span className="menu-label">{k.label}</span>
              {k.help && <span className="menu-detail">{k.help}</span>}
            </button>
          ))}
        </div>
      </Sheet>

      <ErrorBanner error={error} />

      {/* Agents installed on this computer. A phone has none to find. */}
      {data?.local_agents_supported && !editing && !phone && (
        <LocalAgents
          providers={data.providers}
          busy={busy}
          onAdd={(a) => void addLocalAgent(a)}
          onAddByPath={() => startAdd("local_agent")}
        />
      )}

      {!data?.providers.length && !editing && (
        <div className="card">
          <strong>No model is set up yet.</strong>
          <p className="muted" style={{ marginBottom: 0 }}>
            Without one, the app reads the vehicle but cannot explain it. Add
            <strong> Ollama</strong> to use a machine on your own network,
            <strong> OpenRouter</strong> to use its free models with a free key, or
            <strong> Anthropic</strong> for the strongest reasoning.
          </p>
        </div>
      )}

      {data?.providers.map((p) => {
        const probe = probes[p.id];
        const keyLine = (
          <>
            {p.kind === "local_agent" ? (
              <span title="Runs the agent installed on this computer with its own sign-in. No API key is used.">
                your own sign-in
              </span>
            ) : (
              <span>{p.has_key ? `key ${p.key_hint}` : "no key"}</span>
            )}
            {/* Where the key actually is, next to the key itself. The only
                one worth colouring is the plaintext file: everything else is
                "stored properly", and that one is "anything running as you
                can read this". */}
            {p.has_key && (
              <span
                title={p.key_source_explanation}
                style={{ color: p.key_source === "plain_file" ? "var(--caution)" : undefined }}
              >
                {KEY_SOURCE_LABEL[p.key_source]}
                {phone && p.key_source_explanation && <Hint label="Where the key is">{p.key_source_explanation}</Hint>}
              </span>
            )}
          </>
        );
        const probeBanner = probe && probe !== "running" && (
          <div
            className={`banner ${probe.reachable ? "info" : "serious"}`}
            style={{ marginTop: 8, marginBottom: 0 }}
          >
            <span className="b-code">{probe.reachable ? "reachable" : "unreachable"}</span>
            <div>
              {probe.reachable ? (
                <>
                  <div>
                    Answered in {probe.elapsed_ms} ms
                    {probe.models?.length ? ` — ${probe.models.length} models available` : ""}
                  </div>
                  {/* The server flags a model the endpoint does not have, which
                      is the most common misconfiguration and otherwise only
                      shows up on the first real question. */}
                  {probe.detail && <div style={{ marginTop: 4 }}>{probe.detail}</div>}
                </>
              ) : (
                <div>{probe.error?.message ?? "no response"}</div>
              )}
            </div>
          </div>
        );

        if (phone) {
          return (
            <div className="card provider-row" key={p.id}>
              <div className="row" style={{ gap: 8 }}>
                <strong>{p.label}</strong>
                {p.selected && <span className="pill"><span className="dot ready" />in use</span>}
              </div>
              <div className="faint provider-model mono">{p.model || "default model"}</div>
              <div className="provenance provider-key">{keyLine}</div>
              <div className="row provider-actions">
                <button onClick={() => void test(p.id)} disabled={busy || probe === "running"}>
                  {probe === "running" ? <Spinner label="Testing" /> : "Test"}
                </button>
                {!p.selected && (
                  <button onClick={() => void act(() => api.selectProvider(p.id))} disabled={busy}>
                    Use this
                  </button>
                )}
                <ActionMenu
                  title={p.label}
                  items={[
                    { label: "Edit", detail: "Name, model, endpoint, key and speed.", disabled: busy, onSelect: () => startEdit(p) },
                    {
                      label: "Remove",
                      detail: p.selected
                        ? "This is the model in use. Removing it leaves the assistant without one until another is chosen."
                        : "Takes it off this list, with its stored key.",
                      danger: true,
                      disabled: busy,
                      onSelect: () => void act(() => api.deleteProvider(p.id)),
                    },
                  ]}
                />
              </div>
              {probeBanner}
              <Disclosure summary="Details" className="provider-details">
                <div className="provenance">
                  <span>{p.kind}</span>
                  {p.base_url && <span>{p.base_url}</span>}
                  {p.speed_supported && <span>thinking {p.speed === "fast" ? "fast" : "full"}</span>}
                  <span>{p.max_steps ?? 14} steps</span>
                  {p.context_supported && <span>{(p.context_tokens ?? 16384).toLocaleString()} ctx</span>}
                </div>
              </Disclosure>
            </div>
          );
        }

        return (
          <div className="card" key={p.id}>
            <div className="row" style={{ justifyContent: "space-between" }}>
              <div className="row">
                <strong>{p.label}</strong>
                {p.selected && <span className="pill"><span className="dot ready" />in use</span>}
                <span className="tag">{p.kind}</span>
              </div>
              <div className="row">
                <button onClick={() => void test(p.id)} disabled={busy || probe === "running"}>
                  {probe === "running" ? <Spinner label="Testing" /> : "Test"}
                </button>
                {!p.selected && (
                  <button onClick={() => void act(() => api.selectProvider(p.id))} disabled={busy}>
                    Use this
                  </button>
                )}
                <button onClick={() => startEdit(p)} disabled={busy}>Edit</button>
                <button
                  className="danger"
                  onClick={() => void act(() => api.deleteProvider(p.id))}
                  disabled={busy}
                >
                  Remove
                </button>
              </div>
            </div>

            <div className="provenance" style={{ marginTop: 8 }}>
              <span>model {p.model || "default"}</span>
              {p.base_url && <span>{p.base_url}</span>}
              {keyLine}
              {p.speed_supported && <span>thinking {p.speed === "fast" ? "fast" : "full"}</span>}
              <span>{p.max_steps ?? 14} steps</span>
              {p.context_supported && <span>{(p.context_tokens ?? 16384).toLocaleString()} ctx</span>}
            </div>

            {probeBanner}
          </div>
        );
      })}

      {!phone && form}

      {data && data.providers.length > 1 && !editing && (
        <CouncilCard data={data} busy={busy} onSave={(c) => void act(() => api.setCouncil(c))} />
      )}

      <AgentVoice
        purpose={data?.purpose ?? "owner"}
        tone={data?.tone ?? "practical"}
        onChanged={() => void load()}
        phone={phone}
      />

      <OnlineLookup phone={phone} />

      {phone ? (
        <>
          <h2 className="settings-group-title">More</h2>
          <Disclosure summary="Vehicle profiles" className="settings-disclosure">
            <VehicleProfiles phone />
          </Disclosure>
          <Disclosure summary="Report a problem" className="settings-disclosure">
            <ReportingAProblem />
          </Disclosure>
        </>
      ) : (
        <>
          <VehicleProfiles />

          <ReportingAProblem />
        </>
      )}

      <About health={health ?? null} />
    </div>
  );
}

/**
 * The report, and where Send posts it.
 *
 * The two live together because the second decides whether the first has a
 * Send button at all. With no address there is nothing to press and nothing
 * can leave; the report can still be copied or saved.
 */
function ReportingAProblem() {
  // Counts saved changes to the address, so the report below is asked for
  // again and its Send button appears or goes with the address.
  const [changes, setChanges] = useState(0);
  return (
    <>
      <div className="section" style={{ marginTop: 26 }}>
        <h2>Sending what you share</h2>
        <ReportAddress onChanged={() => setChanges((n) => n + 1)} />
      </div>
      <div className="section" style={{ marginTop: 26 }}>
        <h2><span className="desktop-only"><Glyph name="alert" size={19}/></span>Reporting a problem</h2>
        <ProblemReportSection key={changes} />
      </div>
    </>
  );
}

/** Whose word an address is, when it is not the one saved here. */
const ADDRESS_SOURCE: Record<NonNullable<ReportSettings["source"]>, string> = {
  settings: "saved here",
  environment: "the one this app was started with",
  build: "the one this build came with",
};

/**
 * Where Send posts a report. Empty by default, and optional: it is for
 * somebody who runs a report endpoint, or was given the address of one.
 */
function ReportAddress({ onChanged }: { onChanged: () => void }) {
  const [settings, setSettings] = useState<ReportSettings | null>(null);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ failed: boolean; message: string } | null>(null);

  useEffect(() => {
    let cancelled = false;
    api
      .reportSettings()
      .then((s) => {
        if (cancelled) return;
        setSettings(s);
        setDraft(s.address ?? "");
      })
      .catch((e: unknown) => {
        if (!cancelled) setSaid({ failed: true, message: describeError(e).message });
      });
    return () => {
      cancelled = true;
    };
  }, []);

  /** Allow or stop allowing plain HTTP on your own network. Saved at once,
   *  like the other switches here, and whatever is typed above is left alone. */
  async function allowYourNetwork(allowed: boolean) {
    setBusy(true);
    try {
      const s = await api.setReports({ plain_http_on_your_network: allowed });
      setSettings(s);
      setSaid(null);
      onChanged();
    } catch (e) {
      setSaid({ failed: true, message: describeError(e).message });
    } finally {
      setBusy(false);
    }
  }

  async function save(address: string | null) {
    setBusy(true);
    try {
      const s = await api.setReports({ address: address ?? "" });
      setSettings(s);
      setDraft(s.address ?? "");
      setSaid({
        failed: false,
        message: s.address
          ? `Saved. Send will post to ${s.address}.`
          : s.send_to
            ? `Removed. Send goes back to ${s.send_to}.`
            : "Removed. Nothing can be sent; reports and transcripts can still be saved.",
      });
      onChanged();
    } catch (e) {
      // Refused, so nothing changed: the address in use is still the old one.
      setSaid({ failed: true, message: describeError(e).message });
    } finally {
      setBusy(false);
    }
  }

  const typed = draft.trim();
  const unchanged = typed === (settings?.address ?? "");

  return (
    <div className="card">
      <div style={{ fontWeight: 500 }}>Where it is sent</div>
      <div className="explain">
        A saved address overrides the app’s runtime or build default. Removing it restores
        that default. If neither is set, Send buttons stay hidden. You choose what to send
        by pressing the corresponding button: a problem report, what a vehicle taught, and a
        session's transcript (a scan or a recorded drive, with the VIN replaced).
      </div>
      <div className="field" style={{ marginTop: 10 }}>
        <label htmlFor="report-address">Address</label>
        <input
          id="report-address"
          type="url"
          inputMode="url"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          value={draft}
          placeholder="https://reports.example.org"
          disabled={busy || !settings}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !unchanged) void save(typed || null);
          }}
        />
        <span className="faint">
          Must begin with https://. Plain http:// is accepted only for this computer
          {settings?.plain_http_on_your_network ? " and your own network." : "."}
        </span>
      </div>
      <label className="row" style={{ gap: 6, fontSize: 12, marginTop: 10 }}>
        <input
          type="checkbox"
          checked={settings?.plain_http_on_your_network ?? false}
          disabled={busy || !settings}
          onChange={(e) => void allowYourNetwork(e.target.checked)}
        />
        Allow an address on my own network without HTTPS
      </label>
      <div className="explain">
        For an endpoint on a computer of yours, typed as its address on your network, such
        as http://192.168.1.50:8790. What is sent there is not encrypted, so anybody on
        that network could read it, and it only arrives while this device is on that
        network.
      </div>
      <div className="row" style={{ gap: 8, marginTop: 10 }}>
        <button
          className="primary"
          onClick={() => void save(typed || null)}
          disabled={busy || !settings || unchanged}
        >
          {busy ? <Spinner label="Saving" /> : "Save"}
        </button>
        {settings?.address && (
          <button onClick={() => void save(null)} disabled={busy}>
            Remove
          </button>
        )}
      </div>
      {said && (
        said.failed ? (
          <div className="banner serious" style={{ marginTop: 10, marginBottom: 0 }}>
            <span>{said.message}</span>
          </div>
        ) : (
          <div className="faint small-print" style={{ fontSize: 11, marginTop: 8 }}>
            {said.message}
          </div>
        )
      )}
      {settings && !said && (
        <div className="faint small-print" style={{ fontSize: 11, marginTop: 8 }}>
          {settings.send_to && settings.source
            ? settings.source === "settings"
              ? `Send posts to ${settings.send_to}.`
              : `Send posts to ${settings.send_to}, ${ADDRESS_SOURCE[settings.source]}. An address saved here replaces it.`
            : settings.address
              ? "The saved address cannot be used, so there are no Send buttons."
              : "No address, so there are no Send buttons."}
        </div>
      )}
      {settings?.unencrypted && (
        <div className="banner caution" style={{ marginTop: 10, marginBottom: 0 }}>
          <span>What is sent to this address is not encrypted on the way.</span>
        </div>
      )}
    </div>
  );
}

/**
 * What user-supplied vehicle profiles contributed at startup.
 *
 * Shown because silent loading is indistinguishable from not loading. Someone
 * who drops a file in that folder and restarts needs to see either "read it,
 * here is what it added" or "could not read it, here is why" — anything else
 * and they are debugging by guesswork.
 */
function VehicleProfiles({ phone = false }: { phone?: boolean } = {}) {
  const [data, setData] = useState<ProfilesResponse | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    try {
      setData(await api.profiles());
    } catch {
      /* Profiles are optional; a failure to read the report is not fatal. */
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => { void load(); }, [load]);

  const files = data?.report.files ?? [];
  const failures = files.filter((f) => f.error);

  const about = (
    <>
      Extra vehicle knowledge you can give the app without reinstalling it. Drop a YAML
      file in the folder below and restart — it can add readings this build cannot decode,
      plain-language explanations, or the location of a configuration setting you have
      verified on your own vehicle. Everything loaded this way is labelled on screen with
      the file it came from. The folder contains a README with the format and the method
      for working a mapping out safely.
    </>
  );

  // On a phone there is no folder a person can drop a file into, so the
  // section leads with the way that does work there (Settings on the car,
  // "Add a profile file") and lists what was loaded as rows.
  if (phone) {
    return (
      <div className="vehicle-profiles-phone">
        <div className="explain">
          Profile files add readings, explanations or verified setting locations. Add one from
          Settings on the car.
          <Hint>{about}</Hint>
        </div>
        {failures.length > 0 && (
          <div className="banner serious" style={{ marginTop: 10 }}>
            <span className="b-code">not loaded</span>
            <div>
              {failures.length} file{failures.length === 1 ? "" : "s"} could not be read. The app
              started anyway; these simply contributed nothing.
            </div>
          </div>
        )}
        {files.length > 0 ? (
          <div className="record-list" style={{ marginTop: 10 }}>
            {files.map((f) => (
              <div className="record-item" key={f.path}>
                <div className="mono record-name">{f.source.replace(/^user:/, "")}</div>
                <div className="faint">
                  {f.kind} ·{" "}
                  {f.error ? (
                    <span style={{ color: "var(--serious)" }}>{f.error}</span>
                  ) : (
                    `${f.loaded} definition${f.loaded === 1 ? "" : "s"}`
                  )}
                </div>
              </div>
            ))}
          </div>
        ) : (
          <div className="faint" style={{ marginTop: 10 }}>
            No profile files yet. The app is running on what it shipped with:{" "}
            {data?.feature_count ?? 0} catalogued vehicle settings.
          </div>
        )}
        <button className="mini" style={{ marginTop: 10 }} onClick={() => void load()} disabled={busy}>
          {busy ? <Spinner /> : "Re-read"}
        </button>
      </div>
    );
  }

  return (
    <div className="section" style={{ marginTop: 26 }}>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <h2 style={{ margin: 0 }}><span className="desktop-only"><Glyph name="car" size={19}/></span>Vehicle profiles</h2>
        <button className="mini" onClick={() => void load()} disabled={busy}>
          {busy ? <Spinner /> : "Re-read"}
        </button>
      </div>

      <div className="explain">{about}</div>

      {data?.report.directory && (
        <div className="card" style={{ marginTop: 10 }}>
          <div className="faint" style={{ fontSize: 11, textTransform: "uppercase", letterSpacing: "0.06em" }}>
            Folder
          </div>
          <div className="mono" style={{ fontSize: 12, wordBreak: "break-all" }}>
            {data.report.directory}
          </div>
        </div>
      )}

      {failures.length > 0 && (
        <div className="banner serious" style={{ marginTop: 10 }}>
          <span className="b-code">not loaded</span>
          <div>
            {failures.length} file{failures.length === 1 ? "" : "s"} could not be read. The app
            started anyway; these simply contributed nothing.
          </div>
        </div>
      )}

      {files.length > 0 ? (
        <table style={{ marginTop: 10 }}>
          <thead>
            <tr><th>File</th><th>Kind</th><th>Added</th></tr>
          </thead>
          <tbody>
            {files.map((f) => (
              <tr key={f.path}>
                <td className="mono" style={{ fontSize: 12 }}>{f.source.replace(/^user:/, "")}</td>
                <td>{f.kind}</td>
                <td>
                  {f.error ? (
                    <span style={{ color: "var(--serious)" }}>{f.error}</span>
                  ) : (
                    `${f.loaded} definition${f.loaded === 1 ? "" : "s"}`
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <div className="faint" style={{ marginTop: 10, fontSize: 12 }}>
          No profile files yet. The app is running on what it shipped with:{" "}
          {data?.feature_count ?? 0} catalogued vehicle settings.
        </div>
      )}
    </div>
  );
}

const PURPOSE_HELP =
  "This changes what the assistant thinks you need. As the owner it talks about what is wrong, how urgent it is, and what you can fix yourself. As a buyer it talks about cost, negotiating position, and what a scan cannot tell you.";
const TONE_HELP =
  "Only how much is said around a finding. What gets read from the vehicle, and how honest the assistant is about uncertainty, do not change.";

/**
 * Who the agent thinks it is talking to, and how blunt to be.
 *
 * The first of these is the single highest-value setting in the product, and it
 * was hardcoded. Everything the agent said assumed a person standing next to a
 * stranger's car deciding whether to buy it — "before you pay full price",
 * "treat whatever it costs as money off", "get a pre-purchase inspection". Told
 * to someone who has owned the truck for six years, that is not caution, it is
 * the app answering a question nobody asked.
 */
function AgentVoice({
  purpose,
  tone,
  onChanged,
  phone = false,
}: {
  purpose: ScanPurpose;
  tone: Tone;
  onChanged: () => void;
  /** Lead with the question and keep the explanation a tap away. */
  phone?: boolean;
}) {
  const [busy, setBusy] = useState(false);

  async function set(body: { purpose?: ScanPurpose; tone?: Tone }) {
    setBusy(true);
    try {
      await api.setVoice(body);
      onChanged();
    } catch {
      /* Advisory: a failure here leaves the previous setting in place. */
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="section agent-voice" style={{ marginTop: 26 }}>
      {phone ? (
        <h2 className="settings-group-title">Who the report is for</h2>
      ) : (
        <h2><span className="desktop-only"><Glyph name="ask" size={19}/></span>How the assistant talks to you</h2>
      )}

      <div className="card">
        <div style={{ fontWeight: 500 }}>
          Is this your vehicle?
          {phone && <Hint>{PURPOSE_HELP}</Hint>}
        </div>
        {!phone && <div className="explain">{PURPOSE_HELP}</div>}
        <div className="seg" style={{ marginTop: 10 }}>
          <button
            aria-pressed={purpose === "owner"}
            disabled={busy}
            onClick={() => void set({ purpose: "owner" })}
          >
            I own it
          </button>
          <button
            aria-pressed={purpose === "buyer"}
            disabled={busy}
            onClick={() => void set({ purpose: "buyer" })}
          >
            I'm thinking of buying it
          </button>
        </div>
      </div>

      <div className="card">
        <div style={{ fontWeight: 500 }}>
          How much explanation?
          {phone && <Hint>{TONE_HELP}</Hint>}
        </div>
        {!phone && <div className="explain">{TONE_HELP}</div>}
        <div className="seg" style={{ marginTop: 10 }}>
          {(["practical", "neutral", "blunt"] as Tone[]).map((t) => (
            <button
              key={t}
              aria-pressed={tone === t}
              disabled={busy}
              onClick={() => void set({ tone: t })}
            >
              {t === "practical" ? "Practical" : t === "neutral" ? "Just the facts" : "Terse"}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}

const LOOKUP_HELP =
  "NHTSA gets the VIN without its last six digits, so it learns the kind of car and not which one, " +
  "and a request for that model's recalls. GitHub gets the make and model. Answers are kept on this " +
  "device. Off, a checkup uses only what is already here.";

/** Whether a checkup may look the car up by itself, and what that sends. */
function OnlineLookup({ phone = false }: { phone?: boolean }) {
  const [on, setOn] = useState<boolean | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let gone = false;
    api.onlineSetting().then((r) => { if (!gone) setOn(r.lookup); }).catch(() => {});
    return () => { gone = true; };
  }, []);

  async function set(lookup: boolean) {
    setFailed(false);
    try {
      setOn((await api.setOnlineSetting(lookup)).lookup);
    } catch {
      setFailed(true);
    }
  }

  return (
    <div className="section agent-voice" style={{ marginTop: 26 }}>
      {phone ? (
        <h2 className="settings-group-title">Looking a car up</h2>
      ) : (
        <h2><span className="desktop-only"><Glyph name="car" size={19}/></span>Looking a car up</h2>
      )}
      <div className="card">
        <div style={{ fontWeight: 500 }}>
          Look new cars up online?
          {phone && <Hint label="What is sent">{LOOKUP_HELP}</Hint>}
        </div>
        <div className="explain">
          Finds the exact model, its recalls, and extra readings other owners worked out.
          {!phone && <> {LOOKUP_HELP}</>}
        </div>
        <div className="seg" style={{ marginTop: 10 }}>
          <button aria-pressed={on === true} disabled={on === null} onClick={() => void set(true)}>
            Automatically
          </button>
          <button aria-pressed={on === false} disabled={on === null} onClick={() => void set(false)}>
            Only when I ask
          </button>
        </div>
        {failed && (
          <div className="banner error" style={{ marginTop: 10 }}>
            <span className="b-code">not saved</span>
            <span>That could not be saved. The setting is as it was.</span>
          </div>
        )}
      </div>
    </div>
  );
}

/**
 * What this app is, what it will not do, and what it is running.
 *
 * The build version matters more than it looks: this project ships by
 * rebuilding an installer, and "which one am I actually running?" has been an
 * open question more than once during development. The rest is the honest
 * summary — what it reads, what it refuses, and where the data lives.
 */
function About({ health }: { health: Health | null }) {
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  // Android's Back closes the box rather than the app.
  useBackHandler(open, close);
  return (
    <div className="section settings-about" style={{ marginTop: 26 }}>
      <div className="row" style={{ gap: 10, alignItems: "center" }}>
        <button onClick={() => setOpen(true)}>About {PRODUCT_NAME}</button>
        <span className="faint" style={{ fontSize: 12 }}>
          version {health?.build_version ?? "?"}
        </span>
      </div>
      {open && <AboutDialog health={health} onClose={close} />}
    </div>
  );
}

/**
 * The About box, deliberately small.
 *
 * It used to be four paragraphs and a table sitting permanently at the bottom
 * of Settings, which is a lot of screen for something read once. The honest
 * content did not deserve deleting, so it moved behind a disclosure rather
 * than out of the app: what it refuses to do and where your data lives are
 * still one click away, they are simply no longer shouted every visit.
 */
function AboutDialog({ health, onClose }: { health: Health | null; onClose: () => void }) {
  return (
    <div className="overlay" onClick={onClose}>
      <div className="dialog about-dialog" onClick={(e) => e.stopPropagation()}>
        <img src={appIcon} alt="" className="about-icon" />
        <div className="about-name">{PRODUCT_NAME}</div>
        <div className="about-tagline">{TAGLINE}</div>

        <div className="about-facts">
          <div><span className="faint">Version</span><span className="mono">{health?.build_version ?? "?"}</span></div>
          <div><span className="faint">Database schema</span><span className="mono">{health?.schema_version ?? "?"}</span></div>
          <div>
            <span className="faint">Scans stored in</span>
            <span className="mono about-path">{health?.database ?? "in memory"}</span>
          </div>
        </div>

        {/* The same list the splash shows, from the same place. Two screens
            with two hand-maintained sets of links is two screens that
            eventually disagree about where the project lives. */}
        <div className="about-links">
          {LINKS.map((l) => (
            <ExternalLink key={l.href} href={l.href} label={l.label} />
          ))}
        </div>

        <details className="about-more">
          <summary>What it does, and what it refuses to do</summary>
          <p>
            An OBD-II scanner with a language model attached. It reads trouble codes from
            every module that answers, the vehicle's own emissions self-tests and how close
            each one is to failing, live sensor data, freeze frames, and the history since
            the codes were last cleared — then explains all of it in plain language.
          </p>
          <p>
            <strong>What it will not do.</strong> It does not program modules or touch
            anything to do with immobilisers, keys or firmware. Changing a vehicle setting
            and clearing trouble codes both need a typed confirmation, and the assistant
            cannot reach either. A measurement can only come from the vehicle: every number
            shown as a reading can show you the exact exchange that produced it. The model
            can still reason wrongly — what it cannot do is have its guess appear as
            something your car said.
          </p>
          <p>
            <strong>Where your data is.</strong> Scans are stored on this machine only. API
            keys go to your operating system's credential store — the same place your
            browser keeps saved passwords — and not into any file this app writes. On a
            machine with no credential store a key stays in the settings file in plain text,
            and the Settings screen says so against that key rather than leaving you to
            assume otherwise. Nothing is uploaded anywhere except the questions you ask a
            hosted model, if you have configured one.
          </p>
        </details>

        <div className="row" style={{ justifyContent: "flex-end", marginTop: 16 }}>
          <button onClick={onClose}>Close</button>
        </div>
      </div>
    </div>
  );
}

/** Model ids a Test of an OpenRouter provider offered, `auto:free` first. */
function openRouterModels(probe: ProbeResult | "running" | undefined): string[] {
  const listed = probe && probe !== "running" ? (probe.models ?? []) : [];
  return listed.includes("auto:free") ? listed : ["auto:free", ...listed];
}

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
function ExternalLink({ href, label }: { href: string | null; label: string }) {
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

/**
 * Agent CLIs already installed on this computer, each one tap from being a
 * provider. They run with the person's own sign-in, so nothing here asks for
 * a key. Finding them runs `--version` and a sign-in check; no prompt is sent.
 */
function LocalAgents({
  providers,
  busy,
  onAdd,
  onAddByPath,
}: {
  providers: ProviderView[];
  busy: boolean;
  onAdd: (agent: DetectedAgent) => void;
  onAddByPath: () => void;
}) {
  const [found, setFound] = useState<LocalAgentsResponse | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let live = true;
    api.localAgents().then(
      (r) => live && setFound(r),
      () => live && setFailed(true),
    );
    return () => { live = false; };
  }, []);

  const added = new Set(providers.filter((p) => p.kind === "local_agent").map((p) => p.local_agent));

  return (
    <div className="card">
      <div className="row" style={{ justifyContent: "space-between" }}>
        <strong><span className="desktop-only"><Glyph name="chip" size={19}/></span>Local agents on this computer</strong>
        <button onClick={onAddByPath} disabled={busy}>Add by path</button>
      </div>
      {!found && !failed && <div className="faint" style={{ marginTop: 6 }}><Spinner label="Looking" /></div>}
      {failed && <div className="faint" style={{ marginTop: 6 }}>Could not look for installed agents.</div>}
      {found && found.agents.length === 0 && (
        <div className="faint" style={{ marginTop: 6 }}>
          None found. Looked for {found.looked_for.map((k) => k.label).join(", ")}.
        </div>
      )}
      {found?.agents.map((a) => (
        <div className="row" key={a.kind} style={{ justifyContent: "space-between", marginTop: 8 }}>
          <div className="row">
            <span>{a.label}</span>
            {a.version && <span className="faint">{a.version}</span>}
            {a.signed_in === false && (
              <span className="faint" style={{ color: "var(--caution)" }}>
                not signed in
              </span>
            )}
          </div>
          {added.has(a.kind) ? (
            <span className="faint">added</span>
          ) : (
            <button onClick={() => onAdd(a)} disabled={busy}>Add</button>
          )}
        </div>
      ))}
      {found && found.agents.length > 0 && (
        <div className="faint" style={{ marginTop: 8 }}>
          Uses your own sign-in, not an API key. Prompts go to the agent&apos;s company.
        </div>
      )}
    </div>
  );
}

/**
 * The Mechanic council: other providers that read the same evidence and give
 * a second opinion on every answer in Ask. The provider in use leads and
 * writes the final answer.
 */
function CouncilCard({
  data,
  busy,
  onSave,
}: {
  data: ProvidersResponse;
  busy: boolean;
  onSave: (c: { enabled: boolean; members: string[] }) => void;
}) {
  const council = data.council ?? { enabled: false, members: [] };
  const max = data.council_max_members ?? 4;
  const lead = data.providers.find((p) => p.selected);
  const others = data.providers.filter((p) => !p.selected);
  const ticked = council.members.filter((id) => others.some((p) => p.id === id));

  function toggle(id: string) {
    const members = ticked.includes(id) ? ticked.filter((m) => m !== id) : [...ticked, id];
    onSave({ enabled: council.enabled, members });
  }

  return (
    <div className="card council-card">
      <label className="row council-option" style={{ gap: 8, cursor: "pointer" }}>
        <input
          type="checkbox"
          checked={council.enabled}
          disabled={busy}
          onChange={(e) => onSave({ enabled: e.target.checked, members: ticked })}
        />
        <strong><span className="desktop-only"><Glyph name="spark" size={19}/></span>Mechanic council</strong>
      </label>
      <div className="faint" style={{ marginTop: 4 }}>
        Ask gets a second opinion from the ones ticked here. {lead ? lead.label : "The provider in use"}{" "}
        reads the vehicle and writes the answer. Slower, and each one uses its own allowance.
      </div>
      {council.enabled && (
        <div style={{ marginTop: 8 }}>
          {others.map((p) => {
            const on = ticked.includes(p.id);
            return (
              <label key={p.id} className="row council-option" style={{ gap: 8, cursor: "pointer" }}>
                <input
                  type="checkbox"
                  checked={on}
                  disabled={busy || (!on && ticked.length >= max)}
                  onChange={() => toggle(p.id)}
                />
                <span>{p.label}</span>
              </label>
            );
          })}
        </div>
      )}
    </div>
  );
}
