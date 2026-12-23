//! OpenRouter's free models, through the real HTTP surface, against the
//! simulated F-250.
//!
//! The one thing stubbed is openrouter.ai itself: a small server on a local
//! port answers `GET /models` with the catalogue recorded on 2026-09-28,
//! `GET /key` the way OpenRouter does for a free account, and
//! `POST /chat/completions` as a model that reads the codes and reports, after
//! the first free models it is offered have failed in the ways free models do.
//! Everything else is real: the router, the settings file, the key lookup, the
//! provider's rotation, the privacy rules, the agent loop, the safety-gated
//! executor and the virtual vehicle.
//!
//! What this cannot show is that openrouter.ai still answers this way. That is
//! the one check left on issue #65, and docs/AT-THE-CAR.md says how to run it.

use aim_api::state::{AppState, PersonalityChoice, ServerConfig, TransportChoice};
use aim_decoders::DecoderSet;
use aim_session::SessionStore;
use aim_simulator::ScenarioId;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CATALOGUE: &str =
    include_str!("../../../core/agent/tests/fixtures/openrouter-models-2026-09-28.json");

/// Stands in for a person's key. Never a real one.
const KEY: &str = "sk-or-v1-test-not-a-real-key";

// ------------------------------------------------------------ fake OpenRouter

#[derive(Clone, Copy)]
enum Mood {
    /// The first free model is busy upstream, the second has been withdrawn,
    /// the third fails inside a 200, and the fourth answers.
    Rough,
    /// The account's free requests for the day are used up.
    DayUsedUp,
}

struct Seen {
    model: String,
    body: Value,
    headers: HeaderMap,
}

struct Fake {
    mood: Mood,
    /// Models in the order they were first asked for.
    tried: Vec<String>,
    chats: Vec<Seen>,
}

type Shared = Arc<Mutex<Fake>>;

async fn fake_openrouter(mood: Mood) -> (String, Shared) {
    let shared: Shared = Arc::new(Mutex::new(Fake { mood, tried: vec![], chats: vec![] }));
    let app = Router::new()
        .route("/models", get(|| async { ([("content-type", "application/json")], CATALOGUE) }))
        .route("/key", get(key))
        .route("/chat/completions", post(chat))
        .with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), shared)
}

fn bearer(headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {KEY}"))
}

/// OpenRouter's `GET /key`, for an account that has bought no credit.
async fn key(headers: HeaderMap) -> Response {
    if !bearer(&headers) {
        let body = json!({"error": {"message": "No auth credentials found", "code": 401}});
        return (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    }
    Json(json!({"data": {"label": "sk-or-v1-tes...", "usage": 0, "limit": null,
                         "is_free_tier": true}}))
    .into_response()
}

async fn chat(
    State(shared): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let model = body["model"].as_str().unwrap_or_default().to_string();
    let mut fake = shared.lock().unwrap();
    fake.chats.push(Seen { model: model.clone(), body: body.clone(), headers: headers.clone() });
    if !bearer(&headers) {
        let body = json!({"error": {"message": "No auth credentials found", "code": 401}});
        return (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    }
    if !fake.tried.contains(&model) {
        fake.tried.push(model.clone());
    }
    let rank = fake.tried.iter().position(|m| *m == model).unwrap();

    match (fake.mood, rank) {
        (Mood::DayUsedUp, _) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": {"code": 429, "message":
                "Rate limit exceeded: free-models-per-day. Add 10 credits to unlock 1000 free \
                 model requests per day"}})),
        )
            .into_response(),
        (Mood::Rough, 0) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": {"code": 429, "message": format!(
                "{model} is temporarily rate-limited upstream. Please retry shortly.")}})),
        )
            .into_response(),
        (Mood::Rough, 1) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": 400, "message": format!("{model} is not a valid model ID")}})),
        )
            .into_response(),
        // A gateway failure reported inside a 200, as OpenRouter does.
        (Mood::Rough, 2) => {
            Json(json!({"error": {"code": 502, "message": "Provider returned error"}})).into_response()
        }
        (Mood::Rough, _) => Json(answer(&model, &body)).into_response(),
    }
}

/// A model that identifies the vehicle, finds its modules, reads their codes,
/// and reports them.
fn answer(model: &str, request: &Value) -> Value {
    let messages = request["messages"].as_array().cloned().unwrap_or_default();
    let called = |tool: &str| {
        messages.iter().any(|m| {
            m["tool_calls"]
                .as_array()
                .is_some_and(|calls| calls.iter().any(|c| c["function"]["name"] == tool))
        })
    };
    let call = |tool: &str, args: Value| {
        json!({"role": "assistant", "content": null, "tool_calls": [{
            "id": format!("call_{tool}"), "type": "function",
            "function": {"name": tool, "arguments": args.to_string()}}]})
    };

    let message = if !called("identify_vehicle") {
        call("identify_vehicle", json!({}))
    } else if !called("scan_modules") {
        call("scan_modules", json!({}))
    } else if !called("read_dtcs") {
        call("read_dtcs", json!({}))
    } else if !called("submit_report") {
        let read: String = messages
            .iter()
            .filter(|m| m["role"] == "tool")
            .filter_map(|m| m["content"].as_str())
            .collect();
        let findings: Vec<Value> = codes_in(&read)
            .into_iter()
            .map(|code| {
                json!({"title": format!("Stored code {code}"), "severity": "serious",
                       "plain_english": "The engine computer has stored a fault.",
                       "source": "catalog", "evidence": [format!("{code} read from the engine")]})
            })
            .collect();
        call(
            "submit_report",
            json!({"verdict": "negotiate", "headline": "The exhaust filter needs attention.",
                   "summary": "The engine has stored exhaust filter codes.",
                   "findings": findings, "not_checked": ["Anything outside the engine"]}),
        )
    } else {
        json!({"role": "assistant", "content": "Report submitted."})
    };

    json!({"id": "gen-test", "model": model, "object": "chat.completion",
           "choices": [{"index": 0, "message": message, "finish_reason": "tool_calls"}],
           "usage": {"prompt_tokens": 100, "completion_tokens": 20}})
}

/// Trouble codes in JSON tool results, as `"code":"P2463"`.
fn codes_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .match_indices("\"code\":\"")
        .filter_map(|(i, m)| text.get(i + m.len()..i + m.len() + 5))
        .filter(|c| {
            let b = c.as_bytes();
            matches!(b[0], b'P' | b'B' | b'C' | b'U') && b[1..].iter().all(u8::is_ascii_hexdigit)
        })
        .map(String::from)
        .collect();
    out.sort();
    out.dedup();
    out
}

// ------------------------------------------------------------- the app itself

struct App {
    base: String,
    client: reqwest::Client,
    _dir: tempfile::TempDir,
}

impl App {
    async fn start() -> App {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("session.sqlite")).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let config = ServerConfig {
            default_transport: TransportChoice::Simulator,
            default_port: None,
            default_scenario: ScenarioId::DpfRegen,
            personality: PersonalityChoice::Genuine,
            bind: addr.to_string(),
            simulator_latency: Duration::ZERO,
            // A temp path: the test must never read the real provider settings.
            online_base: None,
            settings_path: dir.path().join("providers.json"),
            profiles_dir: Some(dir.path().join("profiles")),
            replay: None,
            simulated_vehicle: Default::default(),
            calibrations_dir: Some(dir.path().join("calibrations")),
            handoff: None,
        };
        let app = aim_api::router(AppState::new(store, DecoderSet::generic_obd().unwrap(), config));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        App { base: format!("http://{addr}/api/v1"), client: reqwest::Client::new(), _dir: dir }
    }

    async fn send(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut r = self.client.request(method, format!("{}{path}", self.base));
        if let Some(b) = body {
            r = r.json(&b);
        }
        let r = r.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn ok(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.send(method, path, body).await;
        assert!((200..300).contains(&status), "{path} -> {status}: {value}");
        value
    }

    /// Add OpenRouter the way the Settings screen does, with the model left
    /// as the screen prefills it, pointed at the fake.
    ///
    /// The key is given through the environment variable the credential store
    /// reads first, so the test never writes to this machine's keychain.
    async fn add_openrouter(&self, fake: &str) -> String {
        use reqwest::Method as M;
        let kinds = self.ok(M::GET, "/settings/providers", None).await;
        let kind = kinds["kinds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["id"] == "openrouter")
            .expect("OpenRouter is offered")
            .clone();
        assert_eq!(kind["requires_key"], true);
        assert_eq!(kind["default_model"], "auto:free");
        assert_eq!(kind["default_base_url"], "https://openrouter.ai/api/v1");

        let added = self
            .ok(
                M::POST,
                "/settings/providers",
                Some(json!({"kind": "openrouter", "label": "OpenRouter",
                            "model": kind["default_model"], "base_url": fake})),
            )
            .await;
        let id = added["added"].as_str().unwrap().to_string();
        assert_eq!(added["providers"][0]["locality"], "somebody_else");
        let var: String = id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
            .collect();
        std::env::set_var(format!("AIM_PROVIDER_KEY_{var}"), KEY);
        id
    }
}

// ---------------------------------------------------------------------- tests

#[tokio::test]
async fn an_inspection_runs_to_a_report_on_free_models_that_keep_failing() {
    use reqwest::Method as M;
    let (fake, seen) = fake_openrouter(Mood::Rough).await;
    let app = App::start().await;
    let id = app.add_openrouter(&fake).await;

    // Test: the key is checked and the free models are listed to pick from.
    let probe = app.ok(M::POST, &format!("/settings/providers/{id}/test"), None).await;
    assert_eq!(probe["reachable"], true, "{probe}");
    let models = probe["models"].as_array().unwrap();
    assert_eq!(models[0], "auto:free");
    let catalogue = aim_agent::provider::free_models::free_tool_models(CATALOGUE).unwrap();
    assert_eq!(models.len(), catalogue.len() + 1, "Automatic, then every free model");
    let detail = probe["detail"].as_str().unwrap();
    assert!(detail.contains("50 requests a day"), "{detail}");
    assert!(detail.contains(&catalogue[0].id), "{detail}");
    assert!(seen.lock().unwrap().chats.is_empty(), "Test sends no prompt");

    app.ok(M::POST, "/adapter/connect", Some(json!({}))).await;
    let done = app.ok(M::POST, "/agent/inspect", Some(json!({}))).await;

    // A report, naming the codes the truck holds.
    let report = &done["report"];
    assert_eq!(report["verdict"], "negotiate", "{done}");
    let cited: Vec<String> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["title"].as_str().unwrap().to_string())
        .collect();
    for code in ["P2463", "P242F", "P2002"] {
        assert!(cited.iter().any(|t| t.contains(code)), "{code} in {cited:?}");
    }

    let fake = seen.lock().unwrap();
    let asked: Vec<&str> = fake.chats.iter().map(|c| c.model.as_str()).collect();
    let best: Vec<&str> = catalogue.iter().take(4).map(|m| m.id.as_str()).collect();

    // The first turn went down the catalogue, best first, past a busy model,
    // a withdrawn one and a broken reply, without the person seeing an error.
    assert_eq!(asked[..4], best[..], "{asked:?}");
    // Every turn after that went straight to the one that answered.
    assert!(asked[4..].iter().all(|m| *m == best[3]), "{asked:?}");
    // Four tries for the first turn (identify), then scan, read and report.
    assert_eq!(asked.len(), 4 + 3, "{asked:?}");
    // The withdrawn model was not offered again.
    assert_eq!(asked.iter().filter(|m| **m == best[1]).count(), 1);

    for c in &fake.chats {
        // The VIN stays here: OpenRouter is somebody else's machine.
        let sent = c.body.to_string();
        assert!(!sent.contains(aim_simulator::SIMULATED_VIN), "the VIN reached OpenRouter");
        assert!(!sent.contains(&aim_simulator::SIMULATED_VIN[9..]), "its serial half did too");
        // OpenRouter is told which app this is, and nothing about the person.
        assert_eq!(c.headers["x-title"], "WTFault Scanner");
        assert!(c.headers["http-referer"].to_str().unwrap().contains("wtfault-scanner"));
        assert!(c.body["tools"].as_array().is_some_and(|t| !t.is_empty()));
    }
}

#[tokio::test]
async fn a_used_up_day_is_one_clear_message_not_five_failures() {
    use reqwest::Method as M;
    let (fake, seen) = fake_openrouter(Mood::DayUsedUp).await;
    let app = App::start().await;
    app.add_openrouter(&fake).await;
    app.ok(M::POST, "/adapter/connect", Some(json!({}))).await;

    let (status, body) = app.send(M::POST, "/agent/inspect", Some(json!({}))).await;

    assert!(status >= 400, "{status}: {body}");
    assert_eq!(body["error"]["details"]["agent_code"], "provider_daily_limit", "{body}");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("used up"), "{message}");
    assert!(message.contains("midnight UTC"), "{message}");
    assert!(message.contains("1,000"), "{message}");
    assert_eq!(seen.lock().unwrap().chats.len(), 1, "no other model was tried");
}

#[test]
fn codes_are_read_out_of_tool_results() {
    let text = r#"{"dtcs":[{"code":"P2463"},{"code":"P242F"},{"code":"P2463"}],"code":"not_one"}"#;
    assert_eq!(codes_in(text), ["P242F", "P2463"]);
}
