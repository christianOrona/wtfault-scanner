// Types mirroring docs/API.md. The UI holds no vehicle logic; it renders what
// the core reports, including the parts the core says it is unsure about.

export type PermissionLevel = "L0" | "L1" | "L2" | "L3";
export type Severity = "info" | "caution" | "serious";
export type Verification = "verified" | "unverified" | (string & {});

/** `error.code` is a stable discriminant. Branch on it, never on `message`. */
export type ErrorCode =
  | "no_active_session" | "adapter_busy" | "no_data" | "vehicle_not_responding"
  | "adapter_rejected_command" | "adapter_error" | "adapter_not_identified"
  | "negative_response" | "iso_tp_error" | "transport_timeout"
  | "transport_not_found" | "transport_open_failed" | "decoder_not_found"
  | "decoder_input_invalid" | "operation_not_allowed" | "permission_level_disabled"
  | "confirmation_required" | "precondition_failed" | "capability_missing"
  | "not_found" | "bad_request" | "not_implemented" | "storage_error" | "internal"
  | (string & {});

export interface ApiError {
  code: ErrorCode;
  message: string;
  details?: Record<string, unknown> | null;
  capability_state?: AdapterCapabilities | null;
  provenance?: Provenance | null;
}

export interface Warning {
  code: string;
  message: string;
  severity: Severity;
}

export interface Provenance {
  source: string;
  raw_hex: string | null;
  decoder_id: string | null;
  decoder_version: string | null;
  verification: Verification;
  observed_at: string;
  evidence_ref: number | null;
}

export type DecodedScalar =
  | { type: "number"; value: number }
  | { type: "integer"; value: number }
  | { type: "boolean"; value: boolean }
  | { type: "text"; value: string }
  | { type: "raw"; value: string }
  | { type: "flags"; value: { id: string; label: string; set: boolean }[] };

export interface DecodedValue {
  signal_id: string;
  name: string;
  value: DecodedScalar;
  unit: string | null;
  valid_range: { min: number; max: number } | null;
  out_of_range: boolean;
  provenance: Provenance;
  timestamp: string;
}

/** The section-7 envelope. HTTP 200 only means the operation ran - check `success`. */
export interface ToolResult<D = unknown> {
  tool: string;
  timestamp: string;
  vehicle_session_id: string | null;
  module: string | null;
  success: boolean;
  values: DecodedValue[];
  data: D | null;
  raw_evidence_ref: number | null;
  warnings: Warning[];
  capability_used: string | null;
  execution_time_ms: number | null;
  error: ApiError | null;
}

export type ConnectionState =
  | { state: "disconnected" | "connecting" | "initializing" | "identifying" | "ready" }
  | { state: "degraded"; reason: string }
  | { state: "reconnecting"; attempt: number }
  | { state: "failed"; code: string; detail: string };

export interface AdapterCapabilities {
  transport: string;
  elm327_compatible: boolean;
  can_11_bit: boolean;
  can_29_bit: boolean;
  iso_tp: boolean;
  multiple_can_buses: boolean;
  j2534: boolean;
  supports_transmit: boolean;
  supports_long_messages: boolean;
  max_reliable_throughput: number | null;
  vendor: string | null;
  model: string | null;
  firmware: string | null;
  caveats: string[];
}

export interface AdapterHealth {
  state: ConnectionState;
  requests: number;
  responses: number;
  timeouts: number;
  no_data: number;
  adapter_errors: number;
  mean_latency_ms: number | null;
  battery_voltage: number | null;
  protocol: string | null;
}

export interface AdapterStatus {
  connected: boolean;
  state: ConnectionState;
  descriptor?: string | null;
  session_id?: string | null;
  health?: AdapterHealth | null;
  fitness?: AdapterFitness | null;
  capabilities?: AdapterCapabilities | null;
  vehicle?: Vehicle | null;
  /** What to call it on screen: the looked-up make and model when there is one. */
  vehicle_name?: VehicleName | null;
  /** What the adapter is mid-way through, or null when it is free. */
  busy?: AdapterBusy | null;
  /** True when this snapshot was read before the current request started. */
  stale?: boolean;
}

/** One conversation with the vehicle, in progress.
 *
 * Only one can run at a time — there is one adapter and one set of wires — so
 * this doubles as the reason anything else is waiting. */
export interface AdapterBusy {
  doing: string;
  seconds: number;
}

export interface Scenario {
  id: string;
  description: string;
}

export interface Health {
  service: string;
  api_version: string;
  build_version: string;
  schema_version: number;
  database: string | null;
  bind: string;
  default_transport: string;
  default_scenario: string | null;
  scenarios: Scenario[];
  /** The vehicles the simulator can be. Absent from builds older than this field. */
  default_vehicle?: string;
  vehicles?: { id: string; description: string }[];
  active: { session_id: string; state: ConnectionState; adapter: string } | null;
}

export interface SerialPortInfo {
  name: string;
  kind: string;
  vid: number | null;
  pid: number | null;
  serial_number: string | null;
  manufacturer: string | null;
  product: string | null;
  likely_obd_adapter: boolean;
  /** Why this port is not worth trying, when it is not. */
  unusable_because?: string | null;
}

export interface ProbedPort {
  port: SerialPortInfo;
  identification?: {
    descriptor: string;
    responded: boolean;
    banner: string | null;
    description: string | null;
    elm327_compatible: boolean;
    elapsed_ms: number;
    /** Line speed the device answered at. Null for Bluetooth, which ignores it. */
    baud_rate: number | null;
  } | null;
  error?: ApiError | null;
}

export interface PortsResponse {
  ports: (SerialPortInfo | ProbedPort)[];
  probed: boolean;
}

export interface Capability {
  id: string;
  description: string;
  level: PermissionLevel;
  enabled: boolean;
  mutating: boolean;
  preconditions: string[];
  required_adapter_flags: string[];
}

export interface ObservedConditions {
  ignition_on: boolean | null;
  engine_running: boolean | null;
  battery_voltage: number | null;
  connection_stable: boolean | null;
  vehicle_speed_kph: number | null;
}

export interface CapabilitiesResponse {
  max_enabled_level: PermissionLevel;
  capabilities: Capability[];
  observed_conditions: ObservedConditions | null;
}

export interface ModuleIdentity {
  ecu_name: string | null;
  calibration_ids: string[];
  calibration_verification_numbers: string[];
  /** UDS F197 system name, as the module reported it. */
  system_name?: string | null;
  /** UDS F187 manufacturer spare part number. */
  spare_part_number?: string | null;
  /** UDS F18A system supplier identifier. */
  system_supplier?: string | null;
  /** UDS F191 manufacturer ECU hardware number. */
  hardware_number?: string | null;
  /** UDS F195 system supplier ECU software version. */
  supplier_software_version?: string | null;
  /** Whether those identifiers have been read, so a scan asks each module once. */
  uds_identification_read?: boolean;
}

export interface ModuleRecord {
  id: string;
  session_id: string;
  module_key: string;
  name: string | null;
  address: string;
  protocol: string | null;
  identity: ModuleIdentity;
  software_version: string | null;
  discovered_at: string;
  /** Which bus it answered on. */
  bus?: "primary" | "secondary";
  bus_label?: string;
  /**
   * Whether OBD-II questions can be asked of it at all.
   *
   * False for body and comfort modules: they implement UDS and owe service 01
   * nothing, so a live-data picker built on supported PIDs has nothing to show
   * for them.
   */
  answers_obd2?: boolean;
}

export interface SupportedPid {
  pid: number;
  hex: string;
  signal_id?: string | null;
  name?: string | null;
  unit?: string | null;
  verification?: Verification | null;
  decoder_available: boolean;
  /** How the payload is interpreted: numeric, bitfield, supported_pids, ... */
  kind?: string | null;
  /** False for masks and bitfields - real things, but not gauges. */
  is_measurement?: boolean;
  /** The older signal this one carries the same reading as, on a newer PID. */
  stands_in_for?: string | null;
}

export interface SignalsData {
  module: string;
  count: number;
  pids: SupportedPid[];
}

export type DtcStatus = "confirmed" | "pending" | "permanent";

/**
 * Roughly where on a vehicle something lives. A zone, never a point.
 *
 * `unknown` is a common and correct answer: it covers every code the standard
 * does not place, which is most manufacturer-specific ones. Nothing is drawn
 * for it — a diagram with no highlight invites somebody to read the absence as
 * "it is fine".
 */
export type Region =
  | "engine_bay" | "exhaust" | "fuel_system" | "transmission"
  | "cabin" | "wheels" | "electrical" | "unknown";

/**
 * One KIND of part: what it looks like and where to look. True of that kind
 * of part on any vehicle; never a description of the one on this vehicle.
 */
export interface Part {
  id: string;
  name: string;
  zone: Region;
  looks_like: string;
  find_it: string;
  /** The drawing to use when it shares another part's. Otherwise its own id. */
  sketch?: string | null;
}

export interface Dtc {
  code: string;
  status: DtcStatus;
  module: string;
  description: string | null;
  structural_summary: string | null;
  /** How it failed, for a three-byte code with a standard failure type. */
  failure_type?: string | null;
  verification: Verification;
  is_generic: boolean;
  /** Where it roughly lives, from the SAE subsystem ranges. Often unknown. */
  region: Region;
  /** The kind of part it is about, when the standard gives the code to one. */
  part?: Part | null;
}

export interface DtcData {
  dtcs: Dtc[];
  confirmed_count: number;
  modules_read: string[];
}

export interface VinDecoded {
  vin: string;
  wmi: string;
  vds: string;
  vis: string;
  manufacturer: string | null;
  region: string | null;
  model_year: number | null;
  check_digit_valid: boolean;
}

export interface IdentifyData {
  vin: string;
  vehicle_id: string;
  vin_decoded: VinDecoded;
  reported_by: string | null;
  calibration_ids: string[];
  calibration_verification_numbers: string[];
}

export interface Vehicle {
  id: string;
  vin: string | null;
  make: string | null;
  model: string | null;
  year: number | null;
  trim: string | null;
  engine: string | null;
  transmission: string | null;
  discovered_at: string;
}

export interface ConnectData {
  connection_id: string;
  adapter: string;
  state: ConnectionState;
  protocol: string | null;
  protocol_label: string | null;
  capabilities: AdapterCapabilities;
}

export interface FreezeFrameData {
  module: string;
  frame: number;
  /** False when the module has no frame stored, which is an answer. */
  stored: boolean;
  dtc: string | null;
  dtc_description: string | null;
  dtc_verification: Verification | null;
}

export type EventKind =
  | { kind: "session_started"; label: string | null }
  | { kind: "session_ended" }
  | { kind: "connection_state_changed"; from: string; to: ConnectionState }
  | { kind: "adapter_identified"; capabilities: AdapterCapabilities }
  | { kind: "adapter_request"; command: string }
  | { kind: "adapter_response"; command: string; lines: string[]; elapsed_ms: number; classification: string }
  | { kind: "adapter_failure"; command: string; error: ApiError }
  | { kind: "vehicle_identified"; vin: string; vehicle_id: string }
  | { kind: "module_discovered"; module_key: string; address: string }
  | { kind: "dtc_read"; module_key: string; code: string; status: DtcStatus }
  | { kind: "fault_list_cut_off"; module_key: string; announced: number; received: number }
  | { kind: "measurement_recorded"; module_key: string; signal_id: string; value: number | null; unit: string | null; raw_hex: string | null }
  | { kind: "safety_decision"; operation: string; level: PermissionLevel | null; allowed: boolean; initiator: string; confirmed: boolean; approval?: string; reason: string | null }
  | { kind: "config_write"; feature_id: string; module: string; did: string; before: string; intended: string; reply: string; read_back: string | null; outcome: string }
  | { kind: "tool_invoked"; tool: string; arguments: unknown; initiator: string }
  | { kind: "tool_completed"; tool: string; success: boolean; execution_time_ms: number | null; warnings: Warning[] }
  | { kind: "user_note"; text: string }
  | { kind: string; [k: string]: unknown };

export interface SessionEvent {
  id: number;
  session_id: string;
  seq: number;
  timestamp: string;
  kind: EventKind;
}

export interface SessionRecord {
  id: string;
  vehicle_id: string | null;
  started_at: string;
  ended_at: string | null;
  label: string | null;
}

export interface SessionSummary {
  session: SessionRecord;
  vehicle: Vehicle | null;
  event_count: number;
  module_count: number;
  dtc_count: number;
  measurement_count: number;
}

export interface Measurement {
  session_id: string;
  module_id: string;
  timestamp: string;
  signal_id: string;
  value: number | null;
  text_value: string | null;
  unit: string | null;
  raw_value: string | null;
}

/** Server to client frames on `/api/v1/live`. */
export type LiveFrame =
  | { type: "hello"; min_interval_ms: number; max_signals: number }
  | { type: "subscribed"; module: string; signals: string[]; interval_ms: number }
  | { type: "sample"; result: ToolResult }
  | { type: "unsubscribed" }
  | { type: "error"; error: ApiError };

/** Server to client frames on `/api/v1/sessions/{id}/stream`. */
export type StreamFrame =
  | { type: "event"; event: SessionEvent }
  | { type: "hello"; session_id: string; from_seq: number }
  | { type: "lagged"; missed: number; resume_after_seq: number }
  | { type: "error"; error: ApiError };

// ---------------------------------------------------------------- the agent

export type ProviderKindId =
  | "anthropic"
  | "ollama"
  | "openai_compatible"
  | "xai"
  | "openrouter"
  | "local_agent";

/** An agent CLI installed on this computer, driven with its own sign-in. */
export type LocalAgentKind = "claude_code" | "codex" | "gemini";

/** Where prompts sent to a provider end up. */
export type Locality = "this_machine" | "your_network" | "somebody_else";

/** How much the model should deliberate. Applied differently per provider. */
export type Speed = "quality" | "fast";

export interface ProviderView {
  id: string;
  kind: ProviderKindId;
  label: string;
  base_url: string | null;
  model: string;
  /** Whether a credential is stored. The key itself never crosses the wire. */
  has_key: boolean;
  /** Enough of the key to recognise it, never enough to use it. */
  key_hint: string | null;
  /** Where this provider's key is actually kept: operating_system, environment, plain_file, none. */
  key_source: "operating_system" | "environment" | "plain_file" | "none";
  /** That, in a sentence meant for a person. */
  key_source_explanation: string;
  speed: Speed;
  /** Step ceiling for one inspection, or null for the built-in default. */
  max_steps: number | null;
  /** Output-token ceiling per turn, or null for the default. */
  max_tokens: number | null;
  /** Ollama context window, or null for the default. */
  context_tokens: number | null;
  /** False when this kind of endpoint has no way to honour the speed setting. */
  speed_supported: boolean;
  /** False when a context window does not apply to this endpoint. */
  context_supported: boolean;
  selected: boolean;
  /** Which agent CLI, for a local agent. */
  local_agent?: LocalAgentKind | null;
  /** A path that overrides finding the CLI, for a local agent. */
  executable?: string | null;
  locality?: Locality;
}

/** One agent CLI found on this computer. */
export interface DetectedAgent {
  kind: LocalAgentKind;
  label: string;
  path: string;
  version: string | null;
  /** Null when the CLI has no cheap way to say. */
  signed_in: boolean | null;
  /** Whose computers it sends prompts to. */
  vendor: string;
}

export interface LocalAgentsResponse {
  /** False on phones, where there is nothing to run. */
  supported: boolean;
  agents: DetectedAgent[];
  looked_for: { kind: LocalAgentKind; label: string; command: string; vendor: string }[];
}

/** Other providers that give a second opinion on every answer in Ask. */
export interface CouncilSettings {
  enabled: boolean;
  members: string[];
}

/** One council member's opinion on a turn, or why it gave none. */
export interface CouncilOpinion {
  member: string;
  model: string;
  text: string | null;
  error: string | null;
}

export interface CouncilReport {
  lead: string;
  opinions: CouncilOpinion[];
  /** False when the lead's draft stands alone (nobody answered, or the merge failed). */
  merged: boolean;
}

export interface ProviderKindInfo {
  id: ProviderKindId;
  label: string;
  requires_key: boolean;
  default_base_url: string | null;
  /** A model to prefill, when the kind has an obvious one. */
  default_model?: string | null;
  /** Where to get a key, when the kind needs one. */
  key_url?: string | null;
  help: string;
}

export interface ProvidersResponse {
  /** Whether the user owns this vehicle or is considering buying it. */
  purpose?: ScanPurpose;
  /** How direct the agent should be. */
  tone?: Tone;
  providers: ProviderView[];
  settings_path: string;
  storage_note: string;
  kinds: ProviderKindInfo[];
  council?: CouncilSettings;
  council_max_members?: number;
  local_agents_supported?: boolean;
}

export interface ProbeResult {
  reachable: boolean;
  models?: string[];
  elapsed_ms?: number;
  detail?: string | null;
  error?: { code: string; message: string };
}

/** Whose computer a model runs on, so what is sent to it can be said plainly. */
export type RunsOn = "this_machine" | "your_network" | "somebody_else";

export interface AgentStatus {
  /** Whether the user owns this vehicle or is considering buying it. */
  purpose?: ScanPurpose;
  /** How direct the agent should be. */
  tone?: Tone;
  ready: boolean;
  provider: { id: string; label: string; model: string; runs_on?: RunsOn } | null;
  reason: string | null;
  /** The members sitting on this turn's council; empty when it is off. */
  council?: { id: string; label: string; runs_on?: RunsOn }[];
}

/** Where a claim came from. Drives how it is presented, and it always is. */
export type ClaimSource = "measured" | "catalog" | "model_knowledge";
export type FindingSeverity = "critical" | "serious" | "caution" | "info";
export type ReportVerdict = "walk_away" | "negotiate" | "looks_sound" | "inconclusive";

export interface CostRange {
  low: number;
  high: number;
  currency: string;
  basis: string;
}

export interface Finding {
  title: string;
  severity: FindingSeverity;
  plain_english: string;
  source: ClaimSource;
  evidence?: string[];
  evidence_refs?: number[];
  what_to_do?: string | null;
  estimated_cost?: CostRange | null;
  /**
   * Roughly where this is and what kind of part, read by the core from the
   * first trouble code the finding cites that the standard places. The model
   * does not write this and cannot.
   */
  location?: { code: string; region: Region; part: Part | null } | null;
}

export interface Report {
  verdict: ReportVerdict;
  headline: string;
  summary: string;
  findings: Finding[];
  watch_items?: Finding[];
  not_checked?: string[];
  next_steps?: string[];
}

export type TraceEntry =
  | { type: "thinking"; text: string }
  | { type: "tool"; name: string; arguments: unknown }
  | { type: "tool_done"; name: string; success: boolean; evidence_ref: number | null }
  | { type: "council_opinion"; member: string; success: boolean };

export interface AgentUsage {
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
}

export interface InspectResponse {
  report: Report | null;
  text: string;
  steps: number;
  truncated: boolean;
  usage: AgentUsage;
  trace: TraceEntry[];
}

/**
 * A question the assistant put to the person, with the answers to choose from.
 *
 * Only ever appears when the answer is something the vehicle cannot give:
 * what a dash menu shows, whether a noise happens cold or warm, whether the
 * key is in the car. Answering sends an ordinary message, so a button here is
 * a shortcut to typing and never an action taken on anyone's behalf.
 */
export interface AgentQuestion {
  question: string;
  options: string[];
  /** What the answer would let it work out. Optional. */
  why: string | null;
}

export interface ChatResponse {
  text: string;
  steps: number;
  truncated: boolean;
  usage: AgentUsage;
  trace: TraceEntry[];
  /** Null on almost every turn. */
  question: AgentQuestion | null;
  /** A change the assistant previewed: which setting, and which way. Only
   *  those two things — the card asks the core for a fresh plan before it
   *  draws a button, so nothing the model was shown reaches the person. */
  proposed_change?: ProposedChange | null;
  /** Present when the Mechanic council answered. */
  council?: CouncilReport | null;
}

export interface ProposedChange {
  feature_id: string;
  desired: "on" | "off";
}

/** What the core asks a person to type before it changes something. */
export interface ApprovalChallenge {
  id: string;
  /** The word to type. */
  phrase: string;
  /** What typing it approves, as the audit trail will record it. */
  statement: string;
  expires_in_seconds: number;
}

/** A person's answer to an {@link ApprovalChallenge}. The core checks it. */
export interface ApprovalAnswer {
  id: string;
  typed: string;
}

/** What a configuration write reports, read back from the module. */
export interface ApplyResult {
  feature_id: string;
  /** Whether the record is different from before. Not whether it is what was
   *  asked for: see `verified` and `outcome`. */
  changed: boolean;
  /** Set when nothing was written, e.g. "already_set". */
  reason?: string;
  /** What reading the record back showed. `verified`: it holds what was
   *  written. `not_applied`: it is exactly as it was. `changed_unexpectedly`:
   *  it holds something else. A write whose record could not be read at all
   *  comes back as a failure saying so, not as one of these. */
  outcome?: "verified" | "not_applied" | "changed_unexpectedly";
  /** What the module answered to the write itself. */
  write_reply?: "accepted" | "pending" | "no_answer";
  did?: string;
  module?: string;
  before?: string;
  after?: string;
  state_before?: boolean;
  state_after?: boolean;
  /** True when the module reported back exactly what was written. */
  verified?: boolean;
  /** Most modules only act on a new value at power-up. */
  cycle_ignition_to_apply?: boolean;
}

/** What asking a module whether it takes writes found. */
export interface WriteGateResult {
  module: string;
  writes_open_without_security?: boolean;
  writes_accepted?: boolean;
  verdict?: string;
}

/// One service 06 on-board monitor test result, as the core reports it.
export interface MonitorReading {
  mid: number;
  tid: number;
  name: string;
  system: string | null;
  /** Decided by limits the vehicle itself sent. Exact regardless of scaling. */
  passed: boolean;
  /** How close to the limit, 0 = at it, 1 = mid-band. Null for a flat band. */
  margin: number | null;
  value: number | null;
  min: number | null;
  max: number | null;
  unit: string | null;
  raw: { value: number; min: number; max: number; uasid: number };
  unknown_monitor: boolean;
  unknown_scaling: boolean;
  /** Roughly where what this tests is. */
  region?: Region | null;
  /** The kind of part it tests, for a self-test of one part. */
  part?: Part | null;
}

export interface MonitorTestsData {
  module: string;
  /** False when the vehicle does not implement service 06 at all. */
  supported: boolean;
  /** Set on a pre-CAN vehicle, whose service 06 layout is not decoded. */
  layout_not_decoded?: boolean;
  monitors: MonitorReading[];
  failing?: number;
  marginal?: number;
  marginal_threshold?: number;
  scaling_verification?: Verification;
}

/** Which namespace an explanation lives in. */
export type ExplainKind = "signal" | "code" | "concept";

/** One thing explained at two reading levels. */
export interface Explanation {
  id: string;
  /** For someone with no mechanical background. */
  easy: string;
  /** For someone who could act on it. */
  technical: string;
}

export interface ExplanationsResponse {
  signals: Explanation[];
  codes: Explanation[];
  concepts: Explanation[];
}

export type FeatureSupport = "described_only" | "read_only" | "writable";

export interface FeatureView {
  id: string;
  name: string;
  easy: string;
  technical: string;
  risk: string;
  risk_label: string;
  modules: string[];
  requires: string[];
  support: FeatureSupport;
  verification: Verification;
  source: string | null;
  notes: string | null;
  /** False for classes this product refuses regardless of data. */
  writable_in_principle: boolean;
  /** How much this claim has to do with the vehicle in front of us. */
  authority: Authority;
  /** That, in language meant for a person. */
  authority_explanation: string;
  /**
   * Whether the mapping was measured on this vehicle rather than one like it.
   *
   * A false here is the difference between a fact and a hypothesis, and the
   * screen has to say which it is showing. The server refuses the write either
   * way — this exists so the person is told before they ask, not after.
   */
  measured_on_this_vehicle: boolean;
  /**
   * What FORScan community notes kept on this computer say about the same
   * setting. Claims, shown beside the definition and never merged into it.
   * Absent from older cores.
   */
  community_notes?: CommunityNote[];
}

/** One FORScan community note about a setting, kept locally, never shared. */
export interface CommunityNote {
  name: string;
  technical: string;
  source: string | null;
  authority: Authority;
  licence: string;
}

/** Where an answer came from, best first. Mirrors `aim_decoders::Authority`. */
export type Authority =
  | "measured_this_session"
  | "measured_earlier"
  | "owner_supplied_oem_data"
  | "measured_on_similar_vehicle"
  | "community_this_model"
  | "community_related_model"
  | "generic_standard"
  | "model_knowledge";

export interface FeaturesData {
  features: FeatureView[];
  catalog_size: number;
  narrowed_to_vehicle: boolean;
  /** How many of these were measured on a different, similar vehicle. */
  from_a_similar_vehicle: number;
}

export interface PlanCheck {
  id: string;
  question: string;
  passed: boolean;
  detail: string | null;
  /** True when failing is permanent for this build, not a fixable prerequisite. */
  blocking_by_design: boolean;
}

export interface ChangePlan {
  feature_id: string;
  feature_name: string | null;
  risk: string | null;
  desired: "on" | "off";
  checks: PlanCheck[];
  can_apply: boolean;
  blocked_reason: string | null;
  modules: string[];
  mapping_source: string | null;
  /** The exact bytes this would move, read from the vehicle during the preview.
   *
   * Absent when there is no executable mapping or the record could not be read
   * — both of which a failed check already explains. */
  bytes?: ByteChange | null;
  /** True when the only thing in the way is that nobody has asked the owning
   *  module whether it accepts writes — which the app can do itself, under the
   *  same confirmation as the change. */
  needs_write_gate_probe?: boolean;
  /** True when where this setting lives is unverified, so the vehicle's
   *  behaviour after the change is the measurement. */
  experiment?: boolean;
}

/** What a change does to a module's record, byte for byte. */
export interface ByteChange {
  identifier: string;
  before: string;
  after: string;
  byte_index: number;
  byte_before: string;
  byte_after: string;
  already_as_asked: boolean;
}

/** One user-supplied profile file, and what it contributed. */
export interface ProfileLoad {
  path: string;
  source: string;
  kind: "features" | "pids" | "explanations" | "unrecognised";
  loaded: number;
  error: string | null;
}

export interface ProfilesResponse {
  report: { directory: string | null; files: ProfileLoad[] };
  feature_count: number;
  features_from_profiles: number;
}

export interface ClearResult {
  /** Modules that answered that their codes are erased. */
  cleared_by: string[];
  /** Modules that answered no, and why. Their codes are still stored. */
  refused_by: { address: string; reason: string; refused_because: string }[];
  /** Modules that accepted and had not finished when the adapter stopped listening. */
  unconfirmed: string[];
}

/** Readiness as reported by one module. */
export interface ModuleReadiness {
  module: string;
  address: string;
  name: string | null;
  values: DecodedValue[];
}

export interface ReadinessData {
  modules: ModuleReadiness[];
  module_count: number;
  /** Spread in distance-since-cleared between modules, when they disagree. */
  disagreement_km: number | null;
}

export type ScanPurpose = "owner" | "buyer";
export type Tone = "practical" | "neutral" | "blunt";

/** One fault as UDS reports it: three-byte code plus status bits. */
export interface UdsFault {
  code: string;
  base_code: string;
  description: string | null;
  structural_summary: string | null;
  /** How it failed, from the code's last two digits, when they are standard. */
  failure_type?: string | null;
  is_generic: boolean | null;
  status: number;
  status_summary: string;
  /** Null where the protocol does not report it (pre-CAN): unknown, not no. */
  failing_now: boolean | null;
  confirmed: boolean;
  warning_lamp: boolean | null;
  /** Roughly where, read from the base code. */
  region?: Region | null;
  /** The kind of part, when the standard gives the code to one. */
  part?: Part | null;
}

export interface ScannedModule {
  /** The name every other module endpoint takes, e.g. `ECU_7E8`. */
  module_key?: string;
  /** Null on a pre-CAN vehicle, where modules are not addressed one at a time. */
  request_address: string | null;
  address: string;
  name: string;
  /** True for the legislated emissions block a code reader can also see. */
  in_legislated_range: boolean;
  faults: UdsFault[];
  fault_count: number;
  /**
   * False when the module may keep emissions codes and the scan did not ask
   * for them: an empty `faults` is then not a clean module. Null when it keeps
   * none. True on a pre-CAN vehicle, where those codes are the scan.
   */
  emissions_codes_read?: boolean | null;
  /** Why this module produced no faults, when that needs explaining. */
  note: string | null;
  /**
   * Set when the module's fault list stopped partway. `faults` holds what
   * arrived; this says how much did not.
   */
  cut_off?: string | null;
}

export interface FullScanData {
  modules: ScannedModule[];
  module_count: number;
  fault_count: number;
  addresses_probed: number;
}

/** `not_received`: in the earlier scan, missing from a later list that was cut off. */
export type FaultChange = "appeared" | "gone" | "unchanged" | "not_received";

export interface FaultDelta {
  code: string;
  module: string;
  description: string | null;
  change: FaultChange;
}

export interface SignalDelta {
  signal_id: string;
  unit: string | null;
  before: number;
  after: number;
  delta: number;
  /** Null when the earlier reading was zero. */
  relative: number | null;
  samples_before: number;
  samples_after: number;
}

export interface SessionComparison {
  before: string;
  after: string;
  before_at: string;
  after_at: string;
  days_apart: number;
  faults: FaultDelta[];
  signals: SignalDelta[];
  /** Null when either scan did not read a VIN. */
  same_vehicle: boolean | null;
}

export interface ComparisonResponse {
  comparison: SessionComparison;
  notable_signals: string[];
}

/** What an update check found.
 *
 * `error` is separate from a failed request on purpose: a check that reached
 * GitHub and was refused (rate limit, no network) is a different thing from a
 * check that never ran, and neither should look like "you are up to date". */
/** One identifier range a capability probe asked, or skipped and why. */
export interface ProbedRange {
  from: string;
  to: string;
  purpose: string;
  found: number;
  stopped_early_at?: string | null;
  skipped_because?: string;
}

/** What one module answered to a read-only capability probe. */
export interface ModuleProbeData {
  module: string;
  address: string;
  sessions: { session: string; sub_function: string; granted: boolean; detail?: string; refused_because?: string }[];
  security: { implements_security_access: boolean; note?: string; detail?: string; refused_because?: string } | null;
  identifiers: { did: string; range: string; length: number; bytes: string; text: string | null }[];
  identifier_count: number;
  ranges_probed: ProbedRange[];
}

/** What a background download of the installer is doing. */
export type DownloadStage = "idle" | "downloading" | "ready" | "failed";

export interface DownloadState {
  stage: DownloadStage;
  version: string | null;
  downloaded: number;
  total: number | null;
  path: string | null;
  /** What the installer's SHA-256 was checked against, once it is ready. */
  verified_against: string[];
  error: string | null;
}

/**
 * Something this application has established about one vehicle.
 *
 * Distinct from a reading: a reading is what the vehicle said, a finding is
 * what was concluded from it. Ruled-out findings are the expensive ones and
 * are shown first.
 */
export type FindingOutcome = "established" | "ruled_out" | "observed";

export interface VehicleFinding {
  subject: string;
  outcome: FindingOutcome;
  claim: string;
  evidence: string;
  authority: string;
  observed_at: string;
  session_id: string | null;
}

/** One device's sightings of a fact. */
export interface FactSighting {
  device_id: string;
  device: string | null;
  first_seen_at: string;
  last_seen_at: string;
}

/** A fact about a vehicle, and everywhere it was seen. */
export interface KnownFact extends VehicleFinding {
  id: string;
  first_seen_at: string;
  /** Measured by the app, rather than typed or fetched from elsewhere. */
  measured: boolean;
  sightings: FactSighting[];
}

export interface FactDecision {
  id: string;
  action: string;
  reason: string;
  /** "person", or "model:" and the model's name. */
  decided_by: string;
  decided_at: string;
}

/** Everything known about one subject on one vehicle. */
export interface KnownSubject {
  subject: string;
  standing: "settled" | "open" | "asking" | "unsure";
  shown: (KnownFact & { condition: string | null })[];
  /** Kept, and not shown first. `decision` is what to undo, when it was one. */
  earlier: (KnownFact & { why: string; decision: string | null })[];
  hidden: (KnownFact & { why: string; decision: string | null })[];
  decision: FactDecision | null;
}

/** Facts that contradict each other, for the person to settle. */
export interface KnowledgeQuestion {
  vin: string;
  car: string | null;
  /** The fact the AI model would pick. */
  suggests: string | null;
  reason: string | null;
  asked_by: string | null;
  subject: KnownSubject;
}

export interface KnowledgeQuestions {
  questions: KnowledgeQuestion[];
  /** Subjects with several facts that nobody has fitted together yet. */
  open: number;
}

export interface Reconciling {
  settled: number;
  asking: number;
  open: number;
  problem: string | null;
}

/** A kept chat, as the list shows it. */
export interface ChatInList {
  id: string;
  /** The first question, shortened. */
  title: string;
  /** What the car is called. Null with none, or one that gave no VIN. */
  car: string | null;
  has_car: boolean;
  /** It is about the car that is connected now. */
  this_car: boolean;
  /** False when another car is connected: the answer would be about that one. */
  can_continue: boolean;
  /** A car is connected and has not said which it is, yet or at all. */
  car_unknown: boolean;
  started_at: string;
  updated_at: string;
  questions: number;
}

/** A kept chat, with what was said. */
export interface KeptChat extends ChatInList {
  turns: {
    id: string;
    role: "user" | "assistant";
    content: string;
    reply_to: string | null;
    /** How many were sent. They are not kept. */
    photos: number;
    videos: number;
    tools: string[];
    created_at: string;
  }[];
}

/** How a question is to be kept. Ids are made here, so that an edit can say
 *  what it replaces even when no answer ever came. */
export interface KeepChat {
  chat_id: string;
  question_id: string;
  answer_id: string;
  text: string;
  reply_to?: string;
  replaces: string[];
}

export interface SyncReport {
  facts_received: number;
  decisions_received: number;
  vehicles_received: number;
  sessions_received: number;
  chats_received: number;
  sessions_sent: number;
  knowledge_sent: boolean;
  recordings_waiting: number;
  problems: { file: string; why: string }[];
  stopped: boolean;
}

/** Keeping this device in step with the person's others. */
export interface SyncStatus {
  /** Whether there are details to sign in to Google with. */
  available: boolean;
  client_source: "settings" | "environment" | "build" | null;
  client_id: string | null;
  connected: boolean;
  account: string | null;
  needs_sign_in: boolean;
  device_name: string;
  devices: { name: string; this_one: boolean }[];
  sign_in: { code: string; url: string; seconds_left: number } | null;
  sign_in_problem: string | null;
  running: boolean;
  reconciling: boolean;
  last_good: string | null;
  last: { at: string; ended: { done: SyncReport } | { failed: { why: string } } } | null;
  reconciled: Reconciling | null;
  recordings_on_mobile_data: boolean;
  only_when_asked: boolean;
  reconcile: boolean;
  metered: boolean;
  folder: string;
  manage_url: string;
}

export interface VehicleKnowledge {
  vin?: string;
  count?: number;
  findings?: VehicleFinding[];
  /** Present only when nothing is connected and no VIN was named. */
  vehicles?: { vin: string; findings: number }[];
}

/** A run of the application that started and, one way or another, stopped. */
export interface RunMarker {
  version: string;
  /** RFC 3339. */
  started: string;
  pid: number;
}

/**
 * Everything a person would be asked for when reporting a problem.
 *
 * Assembled by the core rather than here: what gets copied to a clipboard and
 * what gets written to a file are then the same text by construction.
 */
export interface SupportReport {
  generated: string;
  app_version: string;
  os: string;
  /** Set when the previous run never recorded a clean shutdown. */
  previous_run_ended_badly: RunMarker | null;
  log_dir: string | null;
  log_file: string | null;
  has_log: boolean;
  /** The whole report as plain text. */
  text: string;
  /** Where Send posts it, when there is an address. */
  send_to: string | null;
  /** What was taken out of `text`, when identifiers were withheld. */
  withheld: string[];
}

/** Where problem reports go, and who said so. */
export interface ReportSettings {
  /** The address saved in Settings, when there is one. */
  address: string | null;
  /** Whether plain http:// is accepted for a machine on your own network. */
  plain_http_on_your_network: boolean;
  /** Whether Send would leave this machine without encryption. */
  unencrypted: boolean;
  /** Where Send would post right now. `null` means there is no Send. */
  send_to: string | null;
  /** Whose word `send_to` is: Settings, or what the app was started or built with. */
  source: "settings" | "environment" | "build" | null;
}

/** What became of a Send. A failure is an answer, not an error. */
export interface SendOutcome {
  sent: boolean;
  to: string | null;
  reference: string | null;
  reason: string | null;
}

/** What became of sending a session's transcript, and how much was sent. */
export interface TranscriptSent extends SendOutcome {
  /** The size of the transcript, in bytes. */
  bytes: number;
}

export interface UpdateStatus {
  current: string;
  latest: string | null;
  update_available: boolean;
  notes: string | null;
  url: string | null;
  size: number | null;
  error: string | null;
}

/**
 * Whether a manufacturer as-built file is held for this vehicle.
 *
 * The file records how one vehicle was configured at the factory, for *every*
 * module on it — including the ones asleep right now and the ones on a bus the
 * adapter cannot reach. On one 2019 F-250 that was 29 modules against six
 * awake on the bus, which is why the app mentions it unprompted rather than
 * waiting to be asked.
 */
/** What NHTSA vPIC decoded a VIN to. Any field can be missing. */
export interface VpicDecode {
  make: string | null;
  model: string | null;
  model_year: number | null;
  engine: string | null;
  fuel: string | null;
  warning: string | null;
}

/** A vPIC reply kept on this computer for one VIN. */
export interface VpicHeld {
  vin: string;
  fetched_at: string;
  source_url: string;
  /** Null when the kept reply no longer parses. */
  decode: VpicDecode | null;
}

/** The result of asking for a lookup. */
export interface VpicLookup extends VpicHeld {
  /** True when the kept reply was used and nothing was sent. */
  from_cache: boolean;
}

/** Which OBDb signal set belongs to the connected vehicle. Never sends anything. */
export interface ObdbStatus {
  /** Null until the VIN has been looked up with NHTSA; `why_not` says why. */
  repository: string | null;
  why_not?: string;
  kept?: boolean;
  /** Which set is kept: the model's, or the make-level one it falls back to. */
  kept_repository?: string | null;
  source?: string;
}

/** The result of asking for the OBDb signal set. */
export interface ObdbFetch {
  from_cache: boolean;
  /** How many commands the fetched set holds; absent when a kept copy was used. */
  commands?: number;
  repository: string;
  /** True when OBDb had nothing for the model and the make's set was used. */
  make_level?: boolean;
  path: string;
  source: string;
}

/** What a car is called on screen, from its VIN and what was looked up. */
export interface VehicleName {
  /** Year, make and model, as far as they are known. */
  text: string;
  /** Engine, fuel and driven wheels. */
  detail: string | null;
  make: string | null;
  model: string | null;
  year: number | null;
  /** The body, as NHTSA files it, e.g. `Pickup`. */
  body: string | null;
  looked_up: boolean;
}

export interface CheckupStep {
  id: "identify" | "lookup" | "codes" | "computers" | "extras";
  label: string;
  state: "waiting" | "running" | "done" | "skipped" | "failed";
  detail: string | null;
}

/** One problem, ranked and worded by the core. */
export interface CheckupIssue {
  code: string;
  module: string;
  module_name: string;
  title: string;
  failure_type: string | null;
  standing: "active" | "pending" | "stored";
  area: "safety" | "drive" | "comfort" | "network";
  warning_light: boolean;
  /** Not there at the checkup before this one. */
  new: boolean;
  /** When it was read, if that was at an earlier checkup. */
  read_earlier: string | null;
  advice: { means: string; steps: string[] };
  region: Region | null;
  part: Part | null;
}

export interface CheckupSummary {
  taken_at: string;
  /** Whether every computer was asked. */
  complete: boolean;
  headline: { tone: "ok" | "info" | "caution" | "serious"; text: string; detail: string };
  /** The one to look at first is first. */
  issues: CheckupIssue[];
  computers: number;
  silent: number;
  engine_light: boolean | null;
  /** Codes from the checkup before that are no longer there. */
  gone: string[];
}

/** A community reading this car answered. Never verified. */
export interface CheckupExtra {
  id: string;
  name: string;
  value: number;
  unit: string;
  module: string;
  signal_id: string;
  from_catalog: string;
}

export interface Recall {
  campaign: string;
  component: string;
  summary: string;
  consequence: string;
  remedy: string;
  reported: string | null;
  do_not_drive: boolean;
  park_outside: boolean;
}

/** How far a full scan has got. */
export interface ScanProgress {
  /** Reading fault lists, rather than still looking for computers. */
  reading: boolean;
  bus: number;
  buses: number;
  asked: number;
  to_ask: number;
  found: number;
}

/** The checkup that runs on connecting. See docs/API.md. */
export interface CheckupRun {
  running: boolean;
  steps: CheckupStep[];
  name?: VehicleName | null;
  identify?: ToolResult<IdentifyData> | null;
  summary: CheckupSummary | null;
  extras: CheckupExtra[];
  /** Recalls of cars like this one, never of this one. */
  recalls?: { filed_under: string[]; recalls: Recall[]; fetched_at: string } | null;
  last_full?: string | null;
  problem?: string | null;
  scan: ScanProgress | null;
  lookup_allowed: boolean;
}

export interface AsBuiltStatus {
  held: boolean;
  vin: string | null;
  imported_at?: string | null;
  source?: string | null;
  modules_awake_on_the_bus?: number;
  what_it_would_add?: string;
  how_to_get_one?: string[];
  what_it_is_not?: string;
  /** Present instead of the above when no single VIN has been established. */
  why_not_yet?: string;
  /**
   * False when as-built files are not issued for this make at all.
   *
   * Absent from a server that does not report it yet, so only an explicit
   * `false` means unsupported.
   */
  supported_on_this_make?: boolean;
  /** Why the import is not offered on this make, when it is not. */
  why_not_supported?: string | null;
  /**
   * Where the manufacturer publishes the file. Null when no public page is
   * known (a Mazda); absent from an older server, which always meant Ford's.
   */
  download_page?: string | null;
}

/** The result of importing one. */
export interface AsBuiltImport {
  imported: boolean;
  vin: string;
  modules: number;
  lines: number;
  /** How many of those modules are not answering — the reason to have the file. */
  modules_not_answering_on_the_bus: number;
  source: string | null;
}

/** How much confidence the link between this computer and the vehicle has earned. */
export type FitnessGrade = "unmeasured" | "good" | "workable" | "marginal" | "unreliable";

/**
 * What has been measured about the adapter, and what follows from it.
 *
 * The counters were always there; what was missing was anything a person or a
 * model could act on. "345 timeouts" is a fact nobody can use. "A silence
 * through this link is ambiguous, so read less and do not call a clean scan a
 * clean vehicle" changes what happens next.
 */
export interface AdapterFitness {
  grade: FitnessGrade;
  summary: string;
  requests: number;
  timeout_rate: number;
  error_rate: number;
  failure_rate: number;
  mean_latency_ms: number;
  requests_per_second: number | null;
  can_write: boolean;
  reaches_second_bus: boolean;
  /** Whether an absence of findings can be read as an absence of faults. */
  silence_is_evidence: boolean;
  advice: string[];
}

// ------------------------------------------------------------ guided tests

export type EngineKind = "spark_ignition" | "diesel" | "electric";

/** A procedure as `/procedures` lists it. */
export interface ProcedureInfo {
  id: string;
  name: string;
  purpose: string;
  hold_seconds: number;
  safety_notes: string[];
  measures: string[];
  instructions: string[];
  can_run_alone: boolean;
  why_not_alone: string | null;
  /** Empty means any engine. */
  applies_to: EngineKind[];
}

export interface ProcedureCondition {
  condition: { kind: string; [k: string]: unknown };
  instruction: string;
  signal: string | null;
  value: number | null;
  met: boolean;
  unmeasurable: string | null;
}

export type ProcedureStateName = "waiting" | "holding" | "measured" | "lost" | "refused" | "does_not_apply";

/** What a check of a procedure's conditions found. */
export interface ProcedureCheck {
  procedure: string;
  name: string;
  purpose: string;
  state: ProcedureStateName;
  conditions?: ProcedureCondition[];
  all_met?: boolean;
  next_step?: string;
  hold_seconds?: number;
  safety_notes?: string[];
  measures?: string[];
  fuel_type?: string | null;
  engine?: EngineKind | null;
  not_on_this_engine?: string[];
  does_not_apply_because?: string;
  refused_because?: string;
}

/** What a procedure run measured. */
export interface ProcedureMeasurement {
  procedure: string;
  name: string;
  state: ProcedureStateName;
  held_throughout?: boolean;
  declared?: string[];
  not_on_this_engine?: string[];
  unavailable?: string[];
  complete?: boolean;
  fuel_type?: string | null;
  does_not_apply_because?: string;
  conditions?: ProcedureCondition[];
}

/** What a vehicle taught, written to be shared, with no VIN in it. */
export interface Contribution {
  text: string;
  /** How many findings are offered: those no public source already has. */
  findings: number;
  /** Left out because a public source already records them for this model. */
  already_published?: { subject: string; claim: string; source: string }[];
  withheld: string[];
  send_to: string | null;
}

/** One car in the Garage. */
export interface GarageCar {
  id: string;
  vin: string | null;
  nickname: string | null;
  make: string | null;
  model: string | null;
  year: number | null;
  engine: string | null;
  first_seen: string;
  last_seen: string;
  session_count: number;
  latest_codes: string[];
  finding_count: number;
  /** The car connected right now. */
  connected: boolean;
}

export interface GarageResponse {
  cars: GarageCar[];
  current_vehicle_id: string | null;
}

/** One tile of the Live dashboard, as the owner arranged it. */
export interface DashTile {
  /** Signal id, as the live stream names it. */
  signal: string;
  /** A big number, a number with a bar, or a number with a trace. */
  style: "dial" | "number" | "bar" | "spark";
  color?: string;
  us?: boolean;
  /** A wide tile takes the whole row. */
  size: "normal" | "wide";
  /** Warn below this. */
  low?: number | null;
  /** Warn above this. */
  high?: number | null;
  /** Shown on the Android Auto screen. */
  car: boolean;
}

export interface DashboardLayout {
  /** Upper-case VIN, or `default` for cars that gave none. */
  vehicle_key: string;
  active?: string;
  presets?: Record<string, DashTile[]>;
  tiles: DashTile[];
}
