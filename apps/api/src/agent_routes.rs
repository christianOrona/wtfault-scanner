//! HTTP surface for the agent and its settings.
//!
//! Same contract as the rest of `/api/v1`: an operation that *ran* returns 200
//! with an envelope to check, and a malformed request gets a real status code.

use crate::agent::{self, RecordingSink};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use aim_agent::local_agents::LocalAgentKind;
use aim_agent::pictures::{self, Attachment, Picture};
use aim_agent::settings::Speed;
use aim_agent::settings::{CouncilSettings, MAX_COUNCIL_MEMBERS};
use aim_agent::{AgentError, AgentEvent, Message, ProviderConfig, ProviderKind, Secret};
use axum::extract::{Path, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Map an agent failure onto the API's error envelope.
///
/// The distinction that matters to a user is between "you have not set a model
/// up yet" and "the model is broken", so those get different status codes.
fn agent_error(e: AgentError) -> ApiError {
    use aim_types::{AimError, ErrorCode};
    let (code, status_hint) = match &e {
        AgentError::NoProvider(_) | AgentError::MissingCredential { .. } => {
            (ErrorCode::PreconditionFailed, "configure a model provider in Settings")
        }
        AgentError::Unauthorized { .. } => (ErrorCode::OperationNotAllowed, "check the API key"),
        AgentError::Unreachable { .. } => (ErrorCode::TransportOpenFailed, "check the endpoint"),
        AgentError::ConnectionLost { .. } => (ErrorCode::TransportOpenFailed, "ask again"),
        AgentError::Refused { .. } => (ErrorCode::OperationNotAllowed, "the model declined"),
        AgentError::CannotSeePictures { .. } => {
            (ErrorCode::PreconditionFailed, "pick a model that can see pictures")
        }
        AgentError::Settings(_) => (ErrorCode::BadRequest, "check the settings file"),
        AgentError::LocalAgent { .. } => {
            (ErrorCode::PreconditionFailed, "check the local agent is installed and signed in")
        }
        _ => (ErrorCode::Internal, "provider failure"),
    };
    ApiError::new(
        AimError::new(code, e.to_string())
            .with_details(json!({ "agent_code": e.code(), "hint": status_hint })),
    )
}

// ---------------------------------------------------------------- settings

/// `GET /api/v1/settings/providers`
pub async fn list_providers(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let settings = state.settings.load().map_err(agent_error)?;
    Ok(Json(json!({
        "providers": state.settings.views(&settings),
        "purpose": settings.purpose,
        "tone": settings.tone,
        "council": settings.council,
        "council_max_members": MAX_COUNCIL_MEMBERS,
        // No agent CLIs on a phone; the interface hides the whole section.
        "local_agents_supported": LOCAL_AGENTS_SUPPORTED,
        "settings_path": state.settings.path().display().to_string(),
        // Said plainly rather than buried: the user is about to paste a key.
        // Describes where keys go on *this* machine rather than where they go
        // in principle, because on a machine with no credential store those
        // are different answers and the difference is the whole point.
        "storage_note": format!(
            "The settings themselves are kept in this file. Keys are not — they go to {}. \
             Each provider below says where its own key is actually being read from.",
            state.settings.credential_location()
        ),
        "kinds": [
            { "id": "anthropic", "label": "Anthropic (Claude)", "requires_key": true,
              "default_base_url": "https://api.anthropic.com",
              "help": "Strongest reasoning. Needs an API key; your data leaves this machine." },
            { "id": "ollama", "label": "Ollama", "requires_key": false,
              "default_base_url": "http://127.0.0.1:11434",
              "help": "Runs on your own hardware. Point it at a GPU box on your network." },
            { "id": "xai", "label": "xAI (Grok)", "requires_key": true,
              "default_base_url": aim_agent::settings::XAI_BASE_URL,
              "help": "Grok, via xAI's OpenAI-compatible API. Leave the model blank and press Test - it will list what your key can use." },
            { "id": "openrouter", "label": "OpenRouter (free models)", "requires_key": true,
              "default_base_url": aim_agent::provider::openrouter::BASE_URL,
              "default_model": aim_agent::provider::openrouter::AUTO_FREE,
              "key_url": "https://openrouter.ai/keys",
              "help": "Free models, no GPU needed. Needs a free OpenRouter key. Automatic picks the best free model and moves on when one is busy. Free models allow 50 requests a day (an inspection takes 10-30), and whoever serves a free model may keep what it is sent." },
            { "id": "local_agent", "label": "Local agent (Claude Code, Codex, Gemini CLI)",
              "requires_key": false, "default_base_url": null, "default_model": "",
              "help": "An agent already installed and signed in on this computer. Uses your own subscription, not an API key. It has no tools of its own: it reads the vehicle only through this app. Prompts still go to the agent's maker." },
            { "id": "openai_compatible", "label": "OpenAI-compatible", "requires_key": false,
              "default_base_url": null,
              "help": "vLLM, LM Studio, OpenRouter, or anything speaking /chat/completions." }
        ]
    })))
}

/// Body for creating or updating a provider.
#[derive(Debug, Deserialize)]
pub struct ProviderBody {
    kind: ProviderKind,
    label: String,
    #[serde(default)]
    base_url: Option<String>,
    model: String,
    /// Omit to keep the stored key; send `""` to clear it.
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    speed: Speed,
    /// Step ceiling for one inspection; omit for the built-in default.
    #[serde(default)]
    max_steps: Option<usize>,
    /// Output-token ceiling per turn; omit for the built-in default.
    #[serde(default)]
    max_tokens: Option<u32>,
    /// Ollama context window; omit for the built-in default.
    #[serde(default)]
    context_tokens: Option<u32>,
    #[serde(default)]
    select: bool,
    /// Which installed agent, for a `local_agent` provider.
    #[serde(default)]
    local_agent: Option<LocalAgentKind>,
    /// Full path to its executable; omit to let discovery choose.
    #[serde(default)]
    executable: Option<String>,
}

/// Whether this build can run agent CLIs at all.
const LOCAL_AGENTS_SUPPORTED: bool = !cfg!(any(target_os = "android", target_os = "ios"));

/// Refuse a body that cannot describe a working provider of its kind.
fn check_body(body: &ProviderBody) -> ApiResult<()> {
    if body.label.trim().is_empty() {
        return Err(ApiError::bad_request("a provider needs a label"));
    }
    match body.kind {
        // A blank model means the CLI's own default, which is usually right.
        ProviderKind::LocalAgent => {
            if !LOCAL_AGENTS_SUPPORTED {
                return Err(ApiError::bad_request("local agents are not available on this device"));
            }
            if body.local_agent.is_none() {
                return Err(ApiError::bad_request(
                    "a local agent needs to say which one: claude_code, codex or gemini",
                ));
            }
        }
        _ if body.model.trim().is_empty() => {
            return Err(ApiError::bad_request("a provider needs a label and a model"))
        }
        _ => {}
    }
    Ok(())
}

/// `POST /api/v1/settings/providers`
pub async fn add_provider(
    State(state): State<AppState>,
    Json(body): Json<ProviderBody>,
) -> ApiResult<Json<Value>> {
    check_body(&body)?;
    let mut settings = state.settings.load().map_err(agent_error)?;

    let id = format!("prov_{:016x}", fastrand_id());
    let config = ProviderConfig {
        id: id.clone(),
        kind: body.kind,
        label: body.label.trim().to_string(),
        base_url: body.base_url.filter(|u| !u.trim().is_empty()),
        model: body.model.trim().to_string(),
        api_key: body.api_key.filter(|k| !k.is_empty()).map(Secret::new),
        speed: body.speed,
        max_steps: body.max_steps.map(|n| n.clamp(2, 40)),
        max_tokens: body.max_tokens.map(|n| n.clamp(512, 64_000)),
        // Below 2k cannot hold a system prompt plus one tool result; above 128k
        // no consumer card has the VRAM for the KV cache.
        context_tokens: body.context_tokens.map(|n| n.clamp(2_048, 131_072)),
        local_agent: body.local_agent.filter(|_| body.kind == ProviderKind::LocalAgent),
        executable: body
            .executable
            .filter(|e| !e.trim().is_empty() && body.kind == ProviderKind::LocalAgent)
            .map(|e| e.trim().to_string()),
    };

    // First provider is selected automatically: making someone add one and then
    // separately choose it is a step with no decision in it.
    let select = body.select || settings.providers.is_empty();
    settings.providers.push(config);
    if select {
        settings.selected = Some(id.clone());
    }
    state.settings.save(&settings).map_err(agent_error)?;

    Ok(Json(json!({ "providers": state.settings.views(&settings), "added": id })))
}

/// `PUT /api/v1/settings/providers/{id}`
pub async fn update_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ProviderBody>,
) -> ApiResult<Json<Value>> {
    check_body(&body)?;
    let mut settings = state.settings.load().map_err(agent_error)?;
    let existing = settings.providers.iter_mut().find(|p| p.id == id).ok_or_else(|| {
        ApiError::new(aim_types::AimError::new(
            aim_types::ErrorCode::NotFound,
            format!("no provider {id:?}"),
        ))
    })?;

    existing.kind = body.kind;
    existing.label = body.label.trim().to_string();
    existing.base_url = body.base_url.filter(|u| !u.trim().is_empty());
    existing.model = body.model.trim().to_string();
    existing.speed = body.speed;
    // Clamped: one step cannot finish an inspection, and forty is already far
    // past the point where a small model loses the thread.
    existing.max_steps = body.max_steps.map(|n| n.clamp(2, 40));
    existing.max_tokens = body.max_tokens.map(|n| n.clamp(512, 64_000));
    existing.context_tokens = body.context_tokens.map(|n| n.clamp(2_048, 131_072));
    existing.local_agent = body.local_agent.filter(|_| body.kind == ProviderKind::LocalAgent);
    existing.executable = body
        .executable
        .filter(|e| !e.trim().is_empty() && body.kind == ProviderKind::LocalAgent)
        .map(|e| e.trim().to_string());
    // A missing key means "leave it alone"; an empty string means "remove it".
    // Without that distinction, editing the model would silently wipe the key.
    match body.api_key {
        None => {}
        Some(k) if k.is_empty() => existing.api_key = None,
        Some(k) => existing.api_key = Some(Secret::new(k)),
    }
    if body.select {
        settings.selected = Some(id.clone());
    }
    state.settings.save(&settings).map_err(agent_error)?;
    Ok(Json(json!({ "providers": state.settings.views(&settings) })))
}

/// `DELETE /api/v1/settings/providers/{id}`
pub async fn delete_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let mut settings = state.settings.load().map_err(agent_error)?;
    let before = settings.providers.len();
    settings.providers.retain(|p| p.id != id);
    if settings.providers.len() == before {
        return Err(ApiError::new(aim_types::AimError::new(
            aim_types::ErrorCode::NotFound,
            format!("no provider {id:?}"),
        )));
    }
    if settings.selected.as_deref() == Some(id.as_str()) {
        settings.selected = settings.providers.first().map(|p| p.id.clone());
    }
    settings.council.members.retain(|m| m != &id);
    state.settings.save(&settings).map_err(agent_error)?;
    // Saving cannot reach a key whose provider is no longer in the list —
    // nothing iterates over it to notice it should go — so removing it from
    // the credential store is a separate step. Without this, deleting a
    // provider would leave the key in Credential Manager for good.
    state.settings.forget(&id);
    Ok(Json(json!({ "providers": state.settings.views(&settings) })))
}

/// `POST /api/v1/settings/providers/{id}/select`
pub async fn select_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let mut settings = state.settings.load().map_err(agent_error)?;
    if !settings.providers.iter().any(|p| p.id == id) {
        return Err(ApiError::new(aim_types::AimError::new(
            aim_types::ErrorCode::NotFound,
            format!("no provider {id:?}"),
        )));
    }
    settings.selected = Some(id);
    state.settings.save(&settings).map_err(agent_error)?;
    Ok(Json(json!({ "providers": state.settings.views(&settings) })))
}

/// `POST /api/v1/settings/providers/{id}/test`
///
/// Returns 200 with `reachable: false` when the endpoint is down. Being unable
/// to reach a model is a result of the test, not a failure of the request.
pub async fn test_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let settings = state.settings.load().map_err(agent_error)?;
    let config = settings.providers.iter().find(|p| p.id == id).ok_or_else(|| {
        ApiError::new(aim_types::AimError::new(
            aim_types::ErrorCode::NotFound,
            format!("no provider {id:?}"),
        ))
    })?;

    let provider = match config.build() {
        Ok(p) => p,
        Err(e) => {
            return Ok(Json(json!({ "reachable": false, "error":
                { "code": e.code(), "message": e.to_string() } })))
        }
    };

    match provider.probe().await {
        Ok(info) => Ok(Json(json!({
            "reachable": true,
            "models": info.models,
            "elapsed_ms": info.elapsed_ms,
            "detail": info.detail,
        }))),
        Err(e) => Ok(Json(json!({
            "reachable": false,
            "error": { "code": e.code(), "message": e.to_string() },
        }))),
    }
}

/// `GET /api/v1/settings/local-agents` — agent CLIs installed on this computer.
///
/// Runs each one's `--version` and, where it is cheap, its sign-in check. No
/// prompt is sent and no allowance is spent.
pub async fn local_agents() -> ApiResult<Json<Value>> {
    let found = if LOCAL_AGENTS_SUPPORTED {
        aim_agent::local_agents::detect_all(&aim_agent::local_agents::ProcessRunner).await
    } else {
        Vec::new()
    };
    Ok(Json(json!({
        "supported": LOCAL_AGENTS_SUPPORTED,
        "agents": found,
        "looked_for": LocalAgentKind::ALL.iter().map(|k| json!({
            "kind": k, "label": k.label(), "command": k.command(), "vendor": k.vendor(),
        })).collect::<Vec<_>>(),
    })))
}

/// Body for the council setting.
#[derive(Debug, Deserialize)]
pub struct CouncilBody {
    enabled: bool,
    #[serde(default)]
    members: Vec<String>,
}

/// `POST /api/v1/settings/council`
///
/// Members must be configured providers. The lead (the selected provider) may
/// be ticked too, and is simply skipped while it is the lead, so choosing a
/// different lead later does not silently empty the council.
pub async fn set_council(
    State(state): State<AppState>,
    Json(body): Json<CouncilBody>,
) -> ApiResult<Json<Value>> {
    let mut settings = state.settings.load().map_err(agent_error)?;
    let mut members: Vec<String> = Vec::new();
    for id in body.members {
        if !settings.providers.iter().any(|p| p.id == id) {
            return Err(ApiError::bad_request(format!("no provider {id:?}")));
        }
        if !members.contains(&id) {
            members.push(id);
        }
    }
    if members.len() > MAX_COUNCIL_MEMBERS + 1 {
        return Err(ApiError::bad_request(format!(
            "a council has at most {MAX_COUNCIL_MEMBERS} members besides the lead"
        )));
    }
    settings.council = CouncilSettings { enabled: body.enabled, members };
    state.settings.save(&settings).map_err(agent_error)?;
    let sitting: Vec<Value> = settings
        .council_members()
        .iter()
        .map(|p| json!({ "id": p.id, "label": p.label }))
        .collect();
    Ok(Json(json!({ "council": settings.council, "sitting": sitting })))
}

// ------------------------------------------------------------------- agent

/// `GET /api/v1/agent` — whether the agent is usable, and why not if it isn't.
pub async fn agent_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let settings = state.settings.load().map_err(agent_error)?;
    let active = settings.active();
    Ok(Json(json!({
        "ready": active.is_some(),
        "provider": active.map(|p| json!({ "id": p.id, "label": p.label, "model": p.model,
                                          "speed": p.speed, "max_steps": p.max_steps,
                                          // So a picture is not sent without
                                          // saying where it goes.
                                          "runs_on": aim_agent::privacy::locality_of(p).as_str() })),
        "reason": if active.is_some() { Value::Null } else {
            json!("no model provider is configured")
        },
        // The UI needs this to know whether to frame a verdict as a purchase
        // decision or as a maintenance one.
        "purpose": settings.purpose,
        "tone": settings.tone,
        // Who answers alongside the lead in Ask. Empty when the council is off.
        "council": settings.council_members().iter()
            .map(|p| json!({ "id": p.id, "label": p.label,
                "runs_on": aim_agent::privacy::locality_of(p).as_str() })).collect::<Vec<_>>(),
    })))
}

/// Body for an inspection.
#[derive(Debug, Deserialize)]
pub struct InspectBody {
    /// What the user wants to know. Defaults to the buyer's question.
    #[serde(default)]
    pub request: Option<String>,
}

/// The buyer's question, when none was given.
const DEFAULT_INSPECTION: &str = "I am thinking about buying this vehicle. Inspect it and tell me \
                                  what is wrong with it, how serious each thing is, what it is \
                                  likely to cost, and whether I should buy it.";

/// A report with each finding's rough location and kind of part beside it.
///
/// Read from the trouble codes the finding cites, by the same tables the
/// Codes screen uses. The model is never asked where anything is, and the
/// report type has nowhere for it to say: a `location` is added here, after
/// the report has been checked, to the first cited code the standard places.
fn placed_report(report: Option<&aim_agent::Report>, decoders: &aim_decoders::DecoderSet) -> Value {
    let Some(report) = report else { return Value::Null };
    let mut value = serde_json::to_value(report).unwrap_or(Value::Null);
    for (list, findings) in [("findings", &report.findings), ("watch_items", &report.watch_items)] {
        let Some(entries) = value.get_mut(list).and_then(Value::as_array_mut) else { continue };
        for (entry, finding) in entries.iter_mut().zip(findings.iter()) {
            let location = finding.cited_codes().into_iter().find_map(|code| {
                let info = decoders.dtcs.describe(&code).ok()?;
                let placed = decoders.parts.place_dtc(&code, info.system, info.is_generic);
                placed
                    .is_known()
                    .then(|| json!({ "code": code, "region": placed.region, "part": placed.part }))
            });
            if let Some(fields) = entry.as_object_mut() {
                fields.insert("location".into(), location.unwrap_or(Value::Null));
            }
        }
    }
    value
}

/// `POST /api/v1/agent/inspect`
pub async fn inspect(
    State(state): State<AppState>,
    body: Option<Json<InspectBody>>,
) -> ApiResult<Json<Value>> {
    let request = body
        .and_then(|Json(b)| b.request)
        .filter(|r| !r.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_INSPECTION.to_string());

    let mut sink = RecordingSink::default();
    let outcome = agent::run_inspection(&state, &request, &mut sink).await.map_err(agent_error)?;

    Ok(Json(json!({
        "report": placed_report(outcome.report.as_ref(), &state.decoders()),
        "text": outcome.text,
        "steps": outcome.steps,
        "truncated": outcome.truncated,
        "usage": outcome.usage,
        "trace": trace_of(&sink),
    })))
}

/// One turn of a conversation, as the UI sends it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireTurn {
    /// `user` or `assistant`.
    pub role: String,
    /// What was said.
    pub content: String,
    /// Photos or a video sent with it. A user turn only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<WireAttachment>,
}

/// A photo or a video, as the UI sends it. Every picture is a base64 JPEG.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WireAttachment {
    /// One photo.
    Photo {
        /// The picture.
        data: String,
    },
    /// A video, already turned into stills.
    Video {
        /// How much of it the stills cover.
        seconds: f32,
        /// The stills, in order.
        stills: Vec<String>,
    },
}

/// Room for a full set of the largest pictures, as base64, and the prose.
pub const MAX_CHAT_BYTES: usize = pictures::MAX_PICTURES * pictures::MAX_PICTURE_BYTES * 3 / 2;

/// A turn as the agent takes it. Its pictures are checked, and stripped of
/// where they were taken, on the way through.
fn message_of(turn: &WireTurn) -> Result<Message, ApiError> {
    if turn.role == "assistant" {
        if !turn.attachments.is_empty() {
            return Err(ApiError::bad_request("only the person's messages can have pictures"));
        }
        return Ok(Message::assistant(&turn.content));
    }
    let picture = |data: &String| Picture::from_base64(data).map_err(ApiError::bad_request);
    let mut count = 0;
    let mut attachments = Vec::new();
    for a in &turn.attachments {
        attachments.push(match a {
            WireAttachment::Photo { data } => {
                count += 1;
                Attachment::Photo(picture(data)?)
            }
            WireAttachment::Video { seconds, stills } => {
                if stills.is_empty() || !seconds.is_finite() || *seconds < 0.0 {
                    return Err(ApiError::bad_request("the video has nothing in it"));
                }
                count += stills.len();
                let stills = stills.iter().map(picture).collect::<Result<_, _>>()?;
                Attachment::Video { seconds: *seconds, stills }
            }
        });
    }
    if count > pictures::MAX_PICTURES {
        return Err(ApiError::bad_request(format!(
            "one message can have {} pictures at most",
            pictures::MAX_PICTURES
        )));
    }
    Ok(pictures::user_message(&turn.content, attachments))
}

/// Body for a chat turn.
#[derive(Debug, Deserialize)]
pub struct ChatBody {
    /// The conversation so far, oldest first, ending with the new user message.
    pub messages: Vec<WireTurn>,
    /// How to keep the new message and its answer. Without it, neither is.
    #[serde(default)]
    pub keep: Option<crate::chat_routes::Keep>,
}

/// `POST /api/v1/agent/messages`
pub async fn messages(
    State(state): State<AppState>,
    Json(body): Json<ChatBody>,
) -> ApiResult<Json<Value>> {
    if body.messages.is_empty() {
        return Err(ApiError::bad_request("send at least one message"));
    }

    // Only prose, and the person's own pictures, cross this boundary. Tool traffic from a previous turn is
    // not replayed from the client: the client is not the authority on what the
    // vehicle said, and accepting fabricated tool results from it would be a
    // way to put words in the core's mouth.
    let history: Vec<Message> = body.messages.iter().map(message_of).collect::<Result<_, _>>()?;

    let mut kept = None;
    if let (Some(keep), Some(new)) = (&body.keep, body.messages.last()) {
        keep.check(&state).await?;
        let photos =
            new.attachments.iter().filter(|a| matches!(a, WireAttachment::Photo { .. })).count();
        let videos = new.attachments.len() - photos;
        // Before it is asked, so that one nobody answers is there to ask again.
        kept = Some(keep.question(&state, photos as u32, videos as u32).await);
    }

    // On its own, so a person who stops waiting does not cut a read of the
    // vehicle in half. This request is dropped with the connection, `_waiting`
    // with it, and the turn ends at its next question to the model.
    let (_waiting, wanted) = tokio::sync::watch::channel(());
    let turn = tokio::spawn(async move {
        let mut sink = RecordingSink::default();
        let ended = agent::run_chat_turn(&state, history, wanted, &mut sink).await;
        if let (Ok((outcome, _)), Some(keep), Some(true)) = (&ended, &body.keep, kept) {
            let (text, tools) = as_kept(&outcome.text, &sink);
            if !text.is_empty() {
                kept = Some(keep.answer(&state, text, tools).await);
            }
        }
        (ended, sink, kept)
    });
    let (ended, sink, kept) =
        turn.await.map_err(|e| ApiError::internal(format!("the answer was cut short: {e}")))?;
    let (outcome, council) = ended.map_err(agent_error)?;

    Ok(Json(json!({
        "text": outcome.text,
        "steps": outcome.steps,
        "truncated": outcome.truncated,
        "usage": outcome.usage,
        "trace": trace_of(&sink),
        // A question the model put to the person, with the answers it wants to
        // choose between. Null on almost every turn. Answering is an ordinary
        // next message, so nothing here can act on their behalf.
        "question": agent::pending_question(&sink),
        // A change the model previewed, as feature and value only. The
        // interface re-previews it against the vehicle before drawing a button,
        // and a person presses that button or nothing happens.
        "proposed_change": agent::proposed_change(&sink),
        // Present only when a council answered: who sat, what each said, and
        // whether the text above is their merge or the lead's draft alone.
        "council": council,
        // Whether it is in Past chats. Null when that was not asked for, false
        // when the chat was deleted meanwhile, here or on another device.
        "kept": kept,
    })))
}

/// An answer as it is kept: the words, with anything it asked the person at
/// the end, and the names of the tools it used. Not what the tools returned:
/// that is in the visit's recording, and this is what was said.
fn as_kept(text: &str, sink: &RecordingSink) -> (String, Vec<String>) {
    let mut words = text.trim().to_string();
    let asked = agent::pending_question(sink);
    if let Some(q) = asked.as_ref().and_then(|q| q["question"].as_str()) {
        if !words.contains(q) {
            words = format!("{words}\n\n{q}").trim().to_string();
        }
    }
    let mut tools = Vec::new();
    for e in &sink.events {
        if let AgentEvent::ToolStarted { name, .. } = e {
            if name != agent::ASK_THE_PERSON && !tools.contains(name) {
                tools.push(name.clone());
            }
        }
    }
    (words, tools)
}

/// Render the run's events so the UI can show what the agent actually did.
fn trace_of(sink: &RecordingSink) -> Vec<Value> {
    sink.events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Thinking(t) => Some(json!({ "type": "thinking", "text": t })),
            AgentEvent::ToolStarted { name, arguments } => {
                Some(json!({ "type": "tool", "name": name, "arguments": arguments }))
            }
            AgentEvent::ToolFinished { name, success, evidence_ref } => Some(json!({
                "type": "tool_done", "name": name,
                "success": success, "evidence_ref": evidence_ref
            })),
            AgentEvent::CouncilOpinion { member, success } => {
                Some(json!({ "type": "council_opinion", "member": member, "success": success }))
            }
            AgentEvent::Finished => None,
        })
        .collect()
}

/// A short random id without pulling in a dependency for it.
fn fastrand_id() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos =
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    // Mix so consecutive calls do not produce near-identical ids.
    let mut x = nanos ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// How the agent should address this user.
#[derive(Debug, serde::Deserialize)]
pub struct VoiceBody {
    /// Owner or buyer.
    #[serde(default)]
    pub purpose: Option<aim_agent::settings::ScanPurpose>,
    /// How direct to be.
    #[serde(default)]
    pub tone: Option<aim_agent::settings::Tone>,
}

/// The privacy choice: whether the VIN may be sent to a model, and how far.
#[derive(Debug, Deserialize)]
pub struct PrivacyBody {
    share_identifiers: aim_agent::privacy::ShareIdentifiers,
}

/// Set who the agent thinks it is talking to, and how bluntly.
///
/// Separate from provider configuration on purpose: this is a property of the
/// person, not of which model happens to be selected, and it should survive
/// switching from a local model to a hosted one.
pub async fn set_voice(
    State(state): State<AppState>,
    Json(body): Json<VoiceBody>,
) -> ApiResult<Json<Value>> {
    let mut settings = state.settings.load().map_err(agent_error)?;
    if let Some(p) = body.purpose {
        settings.purpose = p;
    }
    if let Some(t) = body.tone {
        settings.tone = t;
    }
    state.settings.save(&settings).map_err(agent_error)?;
    Ok(Json(json!({ "purpose": settings.purpose, "tone": settings.tone })))
}

/// `POST /api/v1/settings/privacy`
///
/// Whether identifying data may be sent to the model, and how far it may go.
pub async fn set_privacy(
    State(state): State<AppState>,
    Json(body): Json<PrivacyBody>,
) -> ApiResult<Json<Value>> {
    let mut settings = state.settings.load().map_err(agent_error)?;
    settings.share_identifiers = body.share_identifiers;
    state.settings.save(&settings).map_err(agent_error)?;
    Ok(Json(privacy_view(&state, &settings)))
}

/// Where the selected model runs, and what that means for the VIN.
///
/// Reported as the *current* situation rather than as an abstract setting. A
/// person asked whether to "share identifying data with hosted models" cannot
/// answer without knowing which of the three situations they are in, and the
/// app knows.
fn privacy_view(_state: &AppState, settings: &aim_agent::settings::ProviderSettings) -> Value {
    use aim_agent::privacy::{locality_of, Locality};
    let active = settings.active();
    let locality = active.map(locality_of);
    let sending = locality.map(|l| settings.share_identifiers.may_send_to(l));

    json!({
        "share_identifiers": settings.share_identifiers,
        "provider": active.map(|p| p.label.clone()),
        "runs_on": locality.map(|l| l.as_str()),
        "runs_on_explanation": locality.map(|l| l.explain()),
        // The answer to the only question that matters, stated outright rather
        // than left to be worked out from the two fields above.
        "vin_is_sent": sending,
        "summary": match (locality, sending) {
            (None, _) => String::from("No model is configured, so nothing is being sent anywhere."),
            (Some(Locality::ThisMachine), Some(true)) => String::from(
                "The VIN is included, and the model runs on this computer, so it does not leave \
                 the machine.",
            ),
            (Some(Locality::YourNetwork), Some(true)) => String::from(
                "The VIN is included and crosses your own network to reach the model. It does \
                 not leave your network.",
            ),
            (Some(Locality::SomebodyElse), Some(true)) => String::from(
                "The VIN is being sent to somebody else's computers. It identifies your vehicle \
                 and, in practice, you.",
            ),
            (Some(_), Some(false)) => String::from(
                "The VIN is withheld. The model is told the vehicle is identified and that the \
                 number is not being shared, so it will not report the VIN as unreadable.",
            ),
            (Some(_), None) => String::from("No model is configured."),
        },
        "options": [
            { "id": "not_beyond_your_network",
              "label": "Keep it on my own network",
              "help": "Send the VIN to a model on this computer or on your own network, and \
                       withhold it from anything else. The default." },
            { "id": "never",
              "label": "Never send it",
              "help": "Withhold the VIN from every model, including one running on this \
                       computer." },
            { "id": "always",
              "label": "Always send it",
              "help": "Send the VIN wherever the model runs, including somebody else's \
                       computers." }
        ]
    })
}

/// `GET /api/v1/settings/privacy`
pub async fn privacy(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let settings = state.settings.load().map_err(agent_error)?;
    Ok(Json(privacy_view(&state, &settings)))
}

/// What `POST /api/v1/settings/reports` takes. Whatever is missing is left as
/// it was, so the address and the switch can each be changed alone.
#[derive(Debug, Deserialize)]
pub struct ReportsBody {
    /// Where Send should post. An empty string removes the saved address.
    #[serde(default)]
    address: Option<String>,
    /// Accept plain `http://` for a machine on the person's own network.
    #[serde(default)]
    plain_http_on_your_network: Option<bool>,
}

/// Where problem reports go, and who said so.
///
/// `address` is what is saved here; `send_to` is where Send would post right
/// now, which without a saved address can still be one the build or the
/// environment gave. `null` for `send_to` means there is no Send.
fn reports_view(settings: &aim_agent::settings::ProviderSettings) -> Value {
    use crate::support::{endpoint_place, EndpointPlace, ReportChoice};
    let effective = crate::support::report_endpoint_from(&ReportChoice::of(settings));
    let send_to = effective.as_ref().map(|(to, _)| to.as_str());
    json!({
        "address": settings.report_endpoint,
        "plain_http_on_your_network": settings.report_plain_http_on_your_network,
        "send_to": send_to,
        "source": effective.as_ref().map(|(_, source)| source),
        // Stated outright, as the VIN is: the one case where a report leaves
        // this machine without encryption.
        "unencrypted": send_to.is_some_and(|to| {
            to.starts_with("http://") && endpoint_place(to) != Some(EndpointPlace::ThisMachine)
        }),
    })
}

/// `GET /api/v1/settings/reports`
pub async fn reports(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let settings = state.settings.load().map_err(agent_error)?;
    Ok(Json(reports_view(&settings)))
}

/// `POST /api/v1/settings/reports`
///
/// Save the address Send posts to, or remove it, and say whether plain HTTP
/// is accepted on the person's own network. An address Send would refuse is
/// refused here, so what is saved is what is used.
pub async fn set_reports(
    State(state): State<AppState>,
    Json(body): Json<ReportsBody>,
) -> ApiResult<Json<Value>> {
    use crate::support::{acceptable_endpoint, endpoint_place, EndpointPlace};
    let mut settings = state.settings.load().map_err(agent_error)?;
    // The switch first, so an address sent with it is judged by it.
    if let Some(allowed) = body.plain_http_on_your_network {
        settings.report_plain_http_on_your_network = allowed;
    }
    let your_network = settings.report_plain_http_on_your_network;

    match body.address.as_deref().map(str::trim) {
        None => {}
        Some("") => settings.report_endpoint = None,
        Some(typed) => {
            // A bare name or number is what most people type. It means HTTPS,
            // except where plain HTTP is accepted: this machine, and with the
            // switch on, the person's own network.
            let address = if typed.contains("://") {
                typed.to_string()
            } else {
                let https = format!("https://{typed}");
                match endpoint_place(&https) {
                    Some(EndpointPlace::ThisMachine) => format!("http://{typed}"),
                    Some(EndpointPlace::YourNetwork) if your_network => format!("http://{typed}"),
                    _ => https,
                }
            };
            let refused = |why: &str| {
                ApiError::new(aim_types::AimError::new(
                    aim_types::ErrorCode::BadRequest,
                    format!("{typed:?} is not an address reports can be sent to: {why}"),
                ))
            };
            let accepted =
                acceptable_endpoint(&address, your_network).ok_or_else(|| match endpoint_place(
                    &address,
                ) {
                    Some(EndpointPlace::YourNetwork) if address.starts_with("http://") => refused(
                        "it is on your own network without HTTPS, which has to be allowed first",
                    ),
                    _ => refused(
                        "it must begin with https://, or http:// for this computer or, when \
                         allowed, your own network",
                    ),
                })?;
            settings.report_endpoint = Some(accepted);
        }
    }
    state.settings.save(&settings).map_err(agent_error)?;
    Ok(Json(reports_view(&settings)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(findings: Value) -> aim_agent::Report {
        serde_json::from_value(json!({
            "verdict": "negotiate",
            "headline": "The exhaust filter is clogging",
            "summary": "Three codes point at the particulate filter.",
            "findings": findings,
        }))
        .expect("a report")
    }

    fn finding(title: &str, evidence: &[&str]) -> Value {
        json!({
            "title": title,
            "severity": "serious",
            "plain_english": "Something is wrong with it.",
            "source": "measured",
            "evidence": evidence,
            "evidence_refs": [12],
        })
    }

    /// A finding is placed by the codes it cites and by nothing else. The
    /// model is not asked where a part is and has no field to say it in.
    #[test]
    fn a_finding_is_placed_by_the_codes_it_cites() {
        let decoders = aim_decoders::DecoderSet::generic_obd().unwrap();
        let report = report(json!([
            finding("Exhaust filter clogging", &["P2463 confirmed", "P242F confirmed"]),
            finding("A module stopped answering", &["U0121 stored"]),
            finding("Running lean and a tired catalyst", &["P0171 pending", "P0420 confirmed"]),
            finding("The battery looks weak", &[]),
        ]));
        let placed = placed_report(Some(&report), &decoders);
        let findings = placed["findings"].as_array().unwrap();

        assert_eq!(findings[0]["location"]["code"], "P2463");
        assert_eq!(findings[0]["location"]["region"], "exhaust");
        assert_eq!(findings[0]["location"]["part"]["id"], "particulate_filter");

        // Nothing the standard places is no location, not a guess.
        assert!(findings[1]["location"].is_null(), "{}", findings[1]);

        // The first cited code that has a place: lean is in the engine bay
        // and about no one part.
        assert_eq!(findings[2]["location"]["code"], "P0171");
        assert_eq!(findings[2]["location"]["region"], "engine_bay");
        assert!(findings[2]["location"]["part"].is_null());

        // Words alone place nothing, whatever they say.
        assert!(findings[3]["location"].is_null(), "{}", findings[3]);

        // Everything the model wrote is still there, unchanged.
        assert_eq!(findings[0]["title"], "Exhaust filter clogging");
        assert_eq!(placed["verdict"], "negotiate");
    }

    /// No report is still no report.
    #[test]
    fn no_report_has_nothing_to_place() {
        let decoders = aim_decoders::DecoderSet::generic_obd().unwrap();
        assert!(placed_report(None, &decoders).is_null());
    }

    /// A model that writes a location into a finding does not get to keep it.
    #[test]
    fn a_location_the_model_wrote_is_not_kept() {
        let decoders = aim_decoders::DecoderSet::generic_obd().unwrap();
        let mut written = finding("The battery looks weak", &[]);
        written["location"] = json!({ "region": "cabin", "code": "P0000" });
        let Ok(report) = serde_json::from_value::<aim_agent::Report>(json!({
            "verdict": "negotiate",
            "headline": "h",
            "summary": "s",
            "findings": [written],
        })) else {
            // Refused outright is as good as dropped.
            return;
        };
        let placed = placed_report(Some(&report), &decoders);
        assert!(placed["findings"][0]["location"].is_null(), "{}", placed["findings"][0]);
    }
}
