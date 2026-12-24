// The one place that knows how to talk to the core.
//
// docs/API.md is explicit that there are exactly two answer shapes, and that
// confusing them is the easiest way to get this UI wrong:
//
//   * a vehicle operation that RAN -> HTTP 200 + ToolResult; check `success`
//   * a request that was WRONG     -> a real status code + error envelope
//
// So `request` throws only for the second kind. A truck that answers NO DATA is
// a diagnostic outcome with evidence attached, and it comes back as a value.

import { toWire } from "../media/pictures";
import type {
  Contribution,
  ReportSettings,
  SendOutcome,
  TranscriptSent,
  ProcedureCheck, ProcedureInfo, ProcedureMeasurement,
  AdapterStatus, CapabilitiesResponse, ConnectData, DtcData, FreezeFrameData,
  Health, IdentifyData, Measurement, ModuleIdentity, ModuleRecord, PortsResponse,
  SessionEvent, SessionSummary, GarageResponse, DashboardLayout, DashTile, SignalsData, ToolResult, ApiError, Dtc, MonitorTestsData,
  VpicHeld, VpicLookup, ObdbStatus, ObdbFetch, ApprovalAnswer, ApprovalChallenge,
  AgentStatus, InspectResponse, ChatResponse as AgentChatResponse, ChatInList, KeepChat, KeptChat,
  ProvidersResponse, ProviderView, ProviderKindId, LocalAgentKind, LocalAgentsResponse, CouncilSettings, ProbeResult, Speed, ExplanationsResponse, FeaturesData, ChangePlan, ApplyResult, WriteGateResult, ProfilesResponse, ClearResult, ReadinessData, ScanPurpose, Tone, KnownSubject, KnowledgeQuestions, Reconciling, SyncStatus, FullScanData, ComparisonResponse, UpdateStatus, DownloadState, ModuleProbeData, VehicleKnowledge, SupportReport, AsBuiltStatus, AsBuiltImport, CheckupRun,
} from "./types";

/**
 * Base URL.
 *
 * Normally empty, which means every request is relative to whatever origin the
 * page was loaded from — and that is always the diagnostic core:
 *
 *  * under `vite dev`, the dev server proxies `/api` to it;
 *  * in the desktop app, the window is loaded from the core's own port and the
 *    core serves the UI as well as the API.
 *
 * Keeping it same-origin is deliberate. The alternative needs CORS headers on a
 * loopback server that can talk to a vehicle, which would let any web page the
 * user visits read the truck. The two overrides below exist for pointing a dev
 * UI at a core running somewhere else, and neither is used in a shipped build.
 */
declare global {
  interface Window {
    __AIM_API_ORIGIN__?: string;
  }
}

export const API_ORIGIN: string =
  window.__AIM_API_ORIGIN__ ??
  (import.meta as { env?: Record<string, string> }).env?.VITE_API_ORIGIN ??
  "";

export const API_BASE = `${API_ORIGIN}/api/v1`;

export function wsUrl(path: string): string {
  if (API_ORIGIN) return `${API_ORIGIN.replace(/^http/, "ws")}/api/v1${path}`;
  const scheme = location.protocol === "https:" ? "wss:" : "ws:";
  return `${scheme}//${location.host}/api/v1${path}`;
}

/** A request the server rejected structurally. Carries the stable `code`. */
export class RequestError extends Error {
  readonly status: number;
  readonly error: ApiError;
  constructor(status: number, error: ApiError) {
    super(error.message);
    this.name = "RequestError";
    this.status = status;
    this.error = error;
  }
  get code() {
    return this.error.code;
  }
}

/** The core is not reachable at all - a different problem from any of its errors. */
export class TransportError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "TransportError";
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  let res: Response;
  try {
    res = await fetch(`${API_BASE}${path}`, {
      ...init,
      headers: {
        ...(init?.body ? { "content-type": "application/json" } : {}),
        ...init?.headers,
      },
    });
  } catch (cause) {
    throw new TransportError(
      `cannot reach the diagnostic core at ${API_BASE || location.origin}. Is aim-api running?`,
    );
  }

  const text = await res.text();
  let body: unknown = null;
  if (text) {
    try {
      body = JSON.parse(text);
    } catch {
      throw new TransportError(`the core answered ${res.status} with a non-JSON body`);
    }
  }

  if (!res.ok) {
    const err = (body as { error?: ApiError } | null)?.error;
    throw new RequestError(
      res.status,
      err ?? { code: "internal", message: `HTTP ${res.status}`, details: null },
    );
  }
  return body as T;
}

const post = <T>(path: string, body?: unknown, signal?: AbortSignal) =>
  request<T>(path, { method: "POST", body: body === undefined ? undefined : JSON.stringify(body), signal });

/** Where an export went. On a phone it is handed to the share sheet
 *  (`shared`) and `path` is inside the app, which is no use to a person. */
export interface Exported {
  path: string;
  directory: string;
  filename: string;
  bytes: number;
  shared: boolean;
}

/** What importing a settings profile would do, before it does any of it. */
export interface ProfilePreview {
  source: string;
  acceptable: boolean;
  changes: {
    id: string;
    name: string;
    overrides_existing: boolean;
    overrides_measured: boolean;
    claimed_verification: string;
    verification_on_import: string;
  }[];
  findings: { code: string; feature_id: string | null; detail: string; severity: string }[];
}

/** How one identifier was obtained. */
export interface IdentitySource {
  kind: "obd_info_type" | "uds_did" | "vin_structure" | "lookup";
  info_type?: number;
  did?: number;
  name?: string;
}

/** What a module said about the software it runs. Each identifier keeps the
 *  request it came from, the raw bytes and an evidence reference. */
export interface CalibrationIdentity {
  module_key: string;
  address: string;
  protocol: string | null;
  fields: Record<
    string,
    { value: string; source: IdentitySource; evidence_ref: number | null; raw_hex: string | null }[]
  >;
  /** Asked for and not given, with which kind of "not given" it was. */
  unanswered: {
    field: string | null;
    source: IdentitySource;
    state: NotGiven;
    reason: string;
    evidence_ref: number | null;
    raw_hex: string | null;
  }[];
}

/** Why an identifier was not given. Each is a different fact. */
export type NotGiven =
  | "not_supported"
  | "refused"
  | "no_answer"
  | "unreadable"
  | "empty"
  | "not_asked"
  | "unspecified";

/** Where one thing about a module stands, in a word. */
export type Availability = "AVAILABLE" | "NOT_SUPPORTED" | "REFUSED" | "READ_FAILED" | "NOT_READ";

/** What reading a module's software identity returns. */
export interface CalibrationRead {
  identity: CalibrationIdentity;
  /** Every field about the module, with where it stands. */
  availability: Record<string, Availability>;
}

/** Whose word something said about a file is. Weakest first. */
export type Basis = "filename" | "user_declared" | "source_declared" | "file_header";

/** What kind of place a file was found in. */
export type SourceKind = "user_folder" | "tool_installation" | "kept" | "other";

/** A calibration file with every judgement made of it, each kept apart:
 *  against the module, of the file itself, what is inside it, who made it. */
export interface Evaluated {
  artifact: {
    sha256: string;
    size: number;
    /** What its name says it is, once any packing is taken off. */
    format: string;
    /** The packing its name states. */
    compression: "gzip" | null;
    filename: string;
    sources: { source: string; kind: SourceKind; reference: string; found_at: string }[];
  };
  matching: {
    status: "EXACT_MATCH" | "PARTIAL_MATCH" | "CONFLICTING_EVIDENCE" | "NO_MATCH" | "UNKNOWN";
    /** Whose word ties the file to the module's calibration. Read the
     *  status with it, never without. */
    rests_on: Basis | null;
    reason: string;
    warnings: string[];
    checks: {
      field: string;
      verdict:
        | "confirmed"
        | "conflict"
        | "conflicting_evidence"
        | "in_file_header"
        | "name_agrees"
        | "name_differs"
        | "unknown";
      reported: string[];
      claimed: [string, Basis][];
      note: string;
    }[];
  };
  validation: {
    status: "VALID" | "INVALID" | "PARTIALLY_VALIDATED" | "UNKNOWN";
    sha256: string | null;
    checks: { what: string; passed: boolean | null; detail: string }[];
  };
  /** What looking inside the file found. The software in it is never read. */
  inspection: {
    compression: "gzip" | null;
    unpack_problem: string | null;
    payload_sha256: string | null;
    payload_size: number | null;
    content: "empty" | "gzip" | "rwd" | "intel_hex" | "s_record" | "opaque";
    rwd: {
      indicator: string;
      layout: string;
      headers_read: boolean;
      groups: { tag: string; texts: string[]; not_shown: number }[];
      header_bytes: number | null;
      problem: string | null;
    } | null;
    software: "PAYLOAD_OPAQUE" | "PAYLOAD_NOT_REACHED";
  };
  /** Who made the file. This build has one answer. */
  origin: { manufacturer: "NOT_ESTABLISHED"; reason: string };
  cached: boolean;
}

/** How searching one source ended. A source that failed or is not there was
 *  not searched: that is not the same as holding nothing. */
export type SourceStatus =
  | "matched"
  | "no_match"
  | "failed"
  | "unavailable"
  | "not_configured"
  | "switched_off";

/** The result of looking for a module's calibration on this computer. */
export interface CalibrationFound {
  module: string;
  folder: string;
  resolution: {
    outcome: "ARTIFACT_FOUND" | "CONFLICTING_EVIDENCE" | "NO_ARTIFACT_FOUND";
    matches: Evaluated[];
    set_aside: Evaluated[];
    /** True when a source that should have been searched could not be. */
    incomplete: boolean;
    sources: {
      source: {
        id: string;
        name: string;
        kind: SourceKind;
        location: string;
        uses_network: boolean;
        enabled: boolean;
      };
      status: SourceStatus;
      searched: boolean;
      offered: number;
      matched: number;
      passed_over: number;
      note: string | null;
      error: string | null;
    }[];
  };
}

/** A calibration file a person added to their folder. */
export interface CalibrationAdded {
  filename: string;
  sha256: string;
  size: number;
  already_there: boolean;
  path: string;
}

/** What importing another install's database added, or would add. */
export interface ImportSummary {
  /** False for a preview: nothing was kept. */
  committed: boolean;
  sessions_added: number;
  sessions_extended: number;
  sessions_already_here: number;
  sessions_skipped: { id: string; reason: string }[];
  vehicles_added: number;
  /** VINs of the sessions added or extended; null for one that never gave a VIN. */
  vehicles: (string | null)[];
  events_added: number;
  measurements_added: number;
  dtcs_added: number;
  captures_added: number;
  findings_added: number;
  findings_updated: number;
  findings_kept: number;
  vehicle_records_taken: number;
  chats_added: number;
}

type WireAttachment = ReturnType<typeof toWire>;

export const api = {
  health: () => request<Health>("/health"),
  capabilities: () => request<CapabilitiesResponse>("/capabilities"),
  explanations: () => request<ExplanationsResponse>("/explanations"),
  profiles: () => request<ProfilesResponse>("/profiles"),
  /** Ask the core whether a newer release exists. Never throws for "no": a
   *  failed check reports its own error rather than looking like "up to date". */
  updateCheck: () => request<UpdateStatus>("/update/check"),
  /** Start fetching the installer in the background. Asking twice is harmless. */
  updateDownload: () => post<DownloadState>("/update/download", {}),
  /** How far along that download is. */
  updateDownloadStatus: () => request<DownloadState>("/update/download"),
  /** Install what has been downloaded. The app closes and comes back updated. */
  updateApply: () =>
    post<{ started: boolean; installer: string; note: string }>("/update/apply", {}),
  /** What this application has established about a vehicle — including what it
   *  has ruled out, which is the expensive kind.
   *
   *  Readable with nothing plugged in: pass a VIN for a specific vehicle, or
   *  omit it for the connected one. With neither, the answer is the list of
   *  vehicles anything is known about. */
  vehicleKnowledge: (vin?: string) =>
    request<VehicleKnowledge>(vin ? `/vehicles/knowledge?vin=${enc(vin)}` : "/vehicles/knowledge"),
  /** Every fact kept about a car, by subject: what is shown, and what is kept
   *  behind it. Omit the VIN for the connected one. */
  carLedger: (vin?: string) =>
    request<{ vin: string; subjects: KnownSubject[] }>(vin ? `/knowledge?vin=${enc(vin)}` : "/knowledge"),
  /** Facts that contradict each other, over every car. */
  knowledgeQuestions: () => request<KnowledgeQuestions>("/knowledge/questions"),
  decideKnowledge: (body: {
    vin: string;
    subject: string;
    choice: "keep" | "both" | "leave" | "hide";
    fact?: string;
  }) => post<{ decision: string; subject: KnownSubject }>("/knowledge/decide", body),
  undoKnowledge: (decision: string) => post<{ undo: string }>("/knowledge/undo", { decision }),
  /** Have the AI model look at facts that do not agree, now. */
  reconcileKnowledge: () => post<Reconciling>("/knowledge/reconcile", {}),

  sync: () => request<SyncStatus>("/sync"),
  syncNow: () => post<SyncStatus>("/sync/run", {}),
  syncConnect: () => post<SyncStatus>("/sync/connect", {}),
  syncCancelConnect: () => request<SyncStatus>("/sync/connect", { method: "DELETE" }),
  syncDisconnect: () => post<SyncStatus>("/sync/disconnect", {}),
  setSync: (body: {
    device_name?: string;
    recordings_on_mobile_data?: boolean;
    only_when_asked?: boolean;
    reconcile?: boolean;
    client_id?: string;
    client_secret?: string;
  }) => post<SyncStatus>("/sync/settings", body),

  /** What this machine knows about how the app is running, and how the last run
   *  ended. Reads local state; sends nothing anywhere. */
  /** The problem report. With `withhold`, VINs and the user's name are taken out. */
  supportReport: (withhold = false) =>
    request<SupportReport>(`/support/report${withhold ? "?withhold=true" : ""}`),
  /** Send the report text, exactly as shown, to the address this build has. */
  supportSend: (text: string) => post<SendOutcome>("/support/send", { text }),
  /** Where Send posts, and whether that came from Settings. */
  reportSettings: () => request<ReportSettings>("/settings/reports"),
  /** Save where Send posts. What is left out stays as it was; an empty
   *  address removes the saved one. */
  setReports: (body: { address?: string; plain_http_on_your_network?: boolean }) =>
    post<ReportSettings>("/settings/reports", body),
  /** What the connected vehicle taught, ready to share. Sends nothing. */
  contribution: () => request<Contribution>("/vehicles/contribution"),
  /** Open the log folder in the desktop's own file manager. */
  supportReveal: () => post<{ opened: string }>("/support/reveal", {}),
  /** Open one of the app's own links in the default browser. The core
   *  refuses anything that is not one. */
  openLink: (url: string) => post<{ opened: string }>("/support/open", { url }),
  exportFile: (body: { filename: string; content: string }) => post<Exported>("/export", body),
  /** Save or share a picture the page drew. */
  exportImage: (filename: string, png: Blob) =>
    request<Exported>(`/export/image?filename=${enc(filename)}`, {
      method: "POST",
      body: png,
      headers: { "content-type": "image/png" },
    }),
  /** A copy of everything this install has recorded, as one database file. */
  exportDatabase: (filename: string) => post<Exported>("/export/database", { filename }),
  /** What a settings profile would add or replace. Changes nothing. */
  previewProfile: (text: string, source: string) =>
    post<{ preview: ProfilePreview }>("/profiles/preview", { text, source }),
  /** Add a settings profile. It is in force from the next connection. */
  importProfile: (text: string, source: string) =>
    post<{ imported: boolean; features: number; reconnect_to_use: boolean; note: string }>(
      "/profiles/import",
      { text, source },
    ),
  /** Read the profiles folder again, for a file put there by hand. */
  reloadProfiles: () =>
    post<{ settings_before: number; settings_now: number; reconnect_to_use: boolean }>(
      "/profiles/reload",
      {},
    ),
  /** Ask a module which software it runs. Reads the vehicle, and only reads. */
  calibrationIdentity: (key: string) =>
    request<ToolResult<CalibrationRead>>(`/modules/${enc(key)}/calibration`),
  /** Look on this computer for a file that is that software. Does not touch
   *  the vehicle and fetches nothing. Finding none is an answer. */
  findCalibration: (identity: CalibrationIdentity) =>
    post<CalibrationFound>("/calibration/find", { identity }),
  /** Put a calibration file the person has into their folder, as it is.
   *  Copied and nothing else: adding a file says nothing about what it is. */
  addCalibrationFile: (file: File) =>
    request<CalibrationAdded>(`/calibration/files?name=${enc(file.name)}`, {
      method: "POST",
      body: file,
      headers: { "content-type": "application/octet-stream" },
    }),
  /** Merge a database exported by another install into this one. With
   *  `dryRun` the answer is what would be added and nothing is kept. */
  importDatabase: (file: Blob, dryRun: boolean) =>
    request<ImportSummary>(`/import/database${dryRun ? "?dry_run=true" : ""}`, {
      method: "POST",
      body: file,
      // Not JSON, and the core refuses anything else: see the route for why.
      headers: { "content-type": "application/octet-stream" },
    }),
  /** One session's adapter exchanges as a replay transcript, VIN anonymised. */
  exportTranscript: (id: string, filename: string) =>
    post<Exported>(`/sessions/${enc(id)}/transcript`, { filename }),
  /** Post that same transcript, VIN anonymised, to the address in Settings. */
  sendTranscript: (id: string) =>
    post<TranscriptSent>(`/sessions/${enc(id)}/transcript/send`, {}),
  setVoice: (body: { purpose?: ScanPurpose; tone?: Tone }) =>
    post<{ purpose: ScanPurpose; tone: Tone }>("/settings/voice", body),
  features: () => request<ToolResult<FeaturesData>>("/features"),
  previewFeature: (id: string, desired: "on" | "off") =>
    post<ToolResult<ChangePlan>>(`/features/${enc(id)}/preview`, { desired }),
  /** Ask the core for an approval of one specific change. It answers with the
   *  word to type; the change is then sent with the `id` and what was typed,
   *  and the core checks both. Nothing here reaches the vehicle. */
  askApproval: (
    what:
      | { action: "change_setting"; feature_id: string; desired: "on" | "off" }
      | { action: "clear_codes"; module?: string },
  ) => post<{ approval: ApprovalChallenge }>("/approvals", what).then((r) => r.approval),
  /** Ask the module that owns a feature whether it takes writes. Writes to an
   *  identifier the module has just said it does not have, so nothing lands.
   *  Runs under the approval for the change it is the first half of. */
  probeFeatureGate: (id: string, desired: "on" | "off", approval: ApprovalAnswer) =>
    post<ToolResult<WriteGateResult>>(`/features/${enc(id)}/write-gate`, { desired, approval }),
  /** Change a setting, under an approval the core issued for exactly this. */
  applyFeature: (id: string, desired: "on" | "off", approval: ApprovalAnswer) =>
    post<ToolResult<ApplyResult>>(`/features/${enc(id)}/apply`, { desired, approval }),

  ports: (probe = false) => request<PortsResponse>(`/adapters/ports${probe ? "?probe=true" : ""}`),
  adapter: () => request<AdapterStatus>("/adapter"),
  connect: (body: { transport?: string; port?: string; scenario?: string; vehicle?: string; label?: string }) =>
    post<ToolResult<ConnectData>>("/adapter/connect", body),
  disconnect: () => post<ToolResult<unknown>>("/adapter/disconnect"),

  identify: () => post<ToolResult<IdentifyData>>("/vehicles/identify"),

  /** The NHTSA vPIC reply kept for the connected vehicle. Never sends anything. */
  /** How far the connected car's checkup has got, or what it found. */
  checkup: () => request<CheckupRun>("/checkup"),
  /** Start one. `everything` asks every computer even if that was done lately. */
  startCheckup: (everything = false) => post<CheckupRun>("/checkup", { everything }),
  /** Stop it, keeping what was read. */
  stopCheckup: () => request<CheckupRun>("/checkup", { method: "DELETE" }),
  /** Whether a checkup may look the car up online by itself. */
  onlineSetting: () => request<{ lookup: boolean }>("/settings/online"),
  setOnlineSetting: (lookup: boolean) => post<{ lookup: boolean }>("/settings/online", { lookup }),
  vpicStatus: () => request<{ cached: VpicHeld | null }>("/vehicles/vpic"),
  /** Look the connected vehicle's VIN up with NHTSA vPIC. Sends the VIN without its serial number, unless a reply is kept. */
  lookupVpic: (refresh = false) => post<VpicLookup>("/vehicles/vpic", { refresh }),
  /** Which OBDb signal set belongs to the connected vehicle. Never sends anything. */
  obdbStatus: () => request<ObdbStatus>("/vehicles/obdb"),
  /** Fetch the connected vehicle's OBDb signal set from GitHub, unless a copy is kept. */
  fetchObdb: (refresh = false) => post<ObdbFetch>("/vehicles/obdb", { refresh }),
  /** Whether an as-built file is held for this vehicle, and how to get one. */
  asBuiltStatus: () => request<ToolResult<AsBuiltStatus>>("/vehicles/as-built"),
  /** Import one. Refused unless its VIN is the connected vehicle's. */
  importAsBuilt: (text: string, source?: string) =>
    post<ToolResult<AsBuiltImport>>("/vehicles/as-built", { text, source }),
  /** Forget it. It names somebody's vehicle, so removing it is one click. */
  forgetAsBuilt: () =>
    request<ToolResult<{ removed: boolean; vin: string }>>("/vehicles/as-built", {
      method: "DELETE",
    }),

  scanModules: () => post<ToolResult<{ modules: ModuleRecord[] }>>("/modules"),
  modules: () => request<{ modules: ModuleRecord[] }>("/modules"),
  moduleIdentity: (key: string) =>
    request<ToolResult<{ module: ModuleRecord; identity: ModuleIdentity }>>(`/modules/${enc(key)}`),
  signals: (key: string) => request<ToolResult<SignalsData>>(`/modules/${enc(key)}/signals`),
  monitorTests: (key: string) =>
    request<ToolResult<MonitorTestsData>>(`/modules/${enc(key)}/monitor-tests`),
  dtcs: (key: string) => request<ToolResult<DtcData>>(`/modules/${enc(key)}/dtcs`),
  /** Read-only: which sessions, security and identifiers a module answers. */
  probeModule: (key: string) =>
    request<ToolResult<ModuleProbeData>>(`/modules/${enc(key)}/capabilities`),
  readiness: () => request<ToolResult<ReadinessData>>("/readiness"),
  scanAllModules: () => post<ToolResult<FullScanData>>("/modules/scan-all"),
  /** The last full scan this session finished, whoever ran it. Asks the
   *  vehicle nothing; asked during a scan, it answers when that scan ends. */
  lastFullScan: () =>
    request<{
      scan: {
        result: ToolResult<FullScanData>;
        by: "assistant" | "person";
        age_seconds: number;
      } | null;
    }>("/modules/scan-all"),
  /** The guided tests this build ships. Touches no vehicle. */
  procedures: () => request<{ procedures: ProcedureInfo[] }>("/procedures"),
  /** Read whether the vehicle is in the state a test needs. Read-only. */
  checkProcedure: (id: string) => request<ToolResult<ProcedureCheck>>(`/procedures/${enc(id)}`),
  /** Take the test's readings, once its conditions hold. Read-only. */
  runProcedure: (id: string) =>
    post<ToolResult<ProcedureMeasurement>>(`/procedures/${enc(id)}/run`),
  compareSessions: (before: string, after: string) =>
    request<ComparisonResponse>(`/sessions/${enc(before)}/compare/${enc(after)}`),
  clearDtcs: (approval: ApprovalAnswer, module?: string) =>
    post<ToolResult<ClearResult>>("/dtcs/clear", { approval, module }),
  freezeFrame: (key: string, frame = 0) =>
    request<ToolResult<FreezeFrameData>>(`/modules/${enc(key)}/freeze-frame?frame=${frame}`),
  read: (key: string, signals: string[]) =>
    post<ToolResult<{ module: string; requested: string[] }>>(`/modules/${enc(key)}/read`, { signals }),

  sessions: (limit = 50) => request<{ sessions: SessionSummary[] }>(`/sessions?limit=${limit}`),

  // ---- garage and dashboard layouts ----

  garage: () => request<GarageResponse>("/garage"),
  renameCar: (id: string, nickname: string | null) =>
    request<{ id: string; nickname: string | null }>(`/garage/${enc(id)}`, {
      method: "PATCH",
      body: JSON.stringify({ nickname }),
    }),
  mergeCar: (id: string, into: string) => post<{ merged: string; into: string }>(`/garage/${enc(id)}/merge`, { into }),
  dashboard: (vin: string | null) =>
    request<DashboardLayout>(`/dashboard${vin ? `?vin=${enc(vin)}` : ""}`),
  saveDashboard: (vin: string | null, tiles: DashTile[], active?: string, presets?: Record<string, DashTile[]>) =>
    request<DashboardLayout>("/dashboard", { method: "PUT", body: JSON.stringify({ vin, tiles, active, presets }) }),
  session: (id: string) => request<SessionDetail>(`/sessions/${enc(id)}`),
  events: (id: string, afterSeq = 0, limit = 500) =>
    request<{ events: SessionEvent[]; after_seq: number; total: number }>(
      `/sessions/${enc(id)}/events?after_seq=${afterSeq}&limit=${limit}`,
    ),
  sessionModules: (id: string) => request<{ modules: ModuleRecord[] }>(`/sessions/${enc(id)}/modules`),
  sessionDtcs: (id: string) => request<{ dtcs: StoredDtc[] }>(`/sessions/${enc(id)}/dtcs`),
  measurements: (id: string, signal?: string, limit = 500) =>
    request<{ measurements: Measurement[] }>(
      `/sessions/${enc(id)}/measurements?limit=${limit}${signal ? `&signal=${enc(signal)}` : ""}`,
    ),

  // ---- the agent ----

  agentStatus: () => request<AgentStatus>("/agent"),

  /**
   * A full inspection. Minutes, not seconds: every step is a model turn plus
   * real adapter round trips, so this uses no client-side timeout and the UI
   * shows progress instead.
   */
  inspect: (userRequest?: string) =>
    post<InspectResponse>("/agent/inspect", { request: userRequest ?? null }),

  /** Aborting `signal` stops the model too, not only the wait for it. */
  ask: (
    messages: { role: "user" | "assistant"; content: string; attachments?: WireAttachment[] }[],
    keep: KeepChat,
    signal?: AbortSignal,
  ) => post<AgentChatResponse>("/agent/messages", { messages, keep }, signal),

  chats: () => request<{ chats: ChatInList[] }>("/chats"),
  chat: (id: string) => request<KeptChat>(`/chats/${enc(id)}`),
  deleteChat: (id: string) => request<{ deleted: boolean }>(`/chats/${enc(id)}`, { method: "DELETE" }),
  /** Undo having asked something again. */
  showTurns: (id: string, show: string[], hide: string[]) =>
    post<{ done: boolean }>(`/chats/${enc(id)}/turns`, { show, hide }),

  // ---- providers ----

  providers: () => request<ProvidersResponse>("/settings/providers"),
  addProvider: (body: ProviderInput) => post<{ providers: ProviderView[] }>("/settings/providers", body),
  updateProvider: (id: string, body: ProviderInput) =>
    request<{ providers: ProviderView[] }>(`/settings/providers/${enc(id)}`, {
      method: "PUT",
      body: JSON.stringify(body),
    }),
  deleteProvider: (id: string) =>
    request<{ providers: ProviderView[] }>(`/settings/providers/${enc(id)}`, { method: "DELETE" }),
  selectProvider: (id: string) =>
    post<{ providers: ProviderView[] }>(`/settings/providers/${enc(id)}/select`),
  testProvider: (id: string) => post<ProbeResult>(`/settings/providers/${enc(id)}/test`),
  /** Agent CLIs installed here. Runs `--version` on each; sends no prompt. */
  localAgents: () => request<LocalAgentsResponse>("/settings/local-agents"),
  setCouncil: (body: CouncilSettings) =>
    post<{ council: CouncilSettings; sitting: { id: string; label: string }[] }>("/settings/council", body),
};

/** Creating or editing a provider. */
export interface ProviderInput {
  kind: ProviderKindId;
  label: string;
  base_url?: string | null;
  model: string;
  /** Omit to keep the stored key; send `""` to clear it. */
  api_key?: string;
  speed?: Speed;
  max_steps?: number | null;
  max_tokens?: number | null;
  context_tokens?: number | null;
  select?: boolean;
  /** Which agent CLI, for kind `local_agent`. */
  local_agent?: LocalAgentKind | null;
  /** Overrides finding the CLI on PATH. */
  executable?: string | null;
}

const enc = encodeURIComponent;

export interface StoredDtc extends Omit<Dtc, "module"> {
  session_id: string;
  module_id: string;
  occurrence: number;
  freeze_frame_ref: number | null;
  read_at: string;
}

export interface SessionDetail {
  session: SessionSummary["session"];
  vehicle: SessionSummary["vehicle"];
  connections: {
    id: string;
    adapter_id: string;
    transport: string;
    connected_at: string;
    disconnected_at: string | null;
    firmware: string | null;
  }[];
  modules: ModuleRecord[];
  dtcs: StoredDtc[];
  test_runs: unknown[];
  diagnoses: unknown[];
  agent_traces: unknown[];
  event_count: number;
}

/**
 * Turn anything thrown by this module into something renderable.
 * A ToolResult failure is not thrown - it is a value - so it is not handled here.
 */
export function describeError(e: unknown): { code: string; message: string } {
  if (e instanceof RequestError) return { code: e.error.code, message: e.error.message };
  if (e instanceof TransportError) return { code: "unreachable", message: e.message };
  return { code: "internal", message: e instanceof Error ? e.message : String(e) };
}
