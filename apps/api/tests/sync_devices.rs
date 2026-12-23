//! Two copies of the app, one person's Drive, and a model that is asked about
//! what does not agree. Through the real HTTP surface of both.
//!
//! Google and the model are stand-ins on this machine. Everything else is
//! real: the routers, the settings files, the databases, the sign-in.

use aim_api::state::{AppState, PersonalityChoice, ServerConfig, TransportChoice};
use aim_decoders::DecoderSet;
use aim_session::{Finding, FindingOutcome, SessionStore};
use aim_simulator::ScenarioId;
use aim_sync::fake::FakeGoogle;
use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use reqwest::Method as M;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const VIN: &str = "1FT7W2BT6KEC00001";
const MODULES: &str = "bus.secondary.modules";
const FOLD: &str = "feature.mirror_fold";

async fn google() -> FakeGoogle {
    FakeGoogle::start().await.unwrap()
}

/// Which Google an app uses comes from the environment, read as it starts. The
/// tests run at the same time and each has its own, so they take turns here.
static ENVIRONMENT: Mutex<()> = Mutex::new(());

fn state_with(google: &FakeGoogle, store: SessionStore, config: ServerConfig) -> AppState {
    let _turn = ENVIRONMENT.lock().unwrap();
    // Kept out of the credential store of whoever runs this.
    std::env::set_var("AIM_KEYS_IN_FILE", "1");
    std::env::set_var("AIM_GOOGLE_CLIENT_ID", "fake-client");
    std::env::set_var("AIM_GOOGLE_CLIENT_SECRET", "fake-secret");
    std::env::set_var("AIM_GOOGLE_ENDPOINT", google.endpoints().api);
    AppState::new(store, DecoderSet::generic_obd().unwrap(), config)
}

struct App {
    base: String,
    client: reqwest::Client,
    store: SessionStore,
    dir: tempfile::TempDir,
}

impl App {
    async fn start(google: &FakeGoogle) -> App {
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
            online_base: Some("http://127.0.0.1:9".into()),
            settings_path: dir.path().join("providers.json"),
            profiles_dir: None,
            replay: None,
            simulated_vehicle: Default::default(),
            calibrations_dir: None,
            handoff: None,
        };
        let state = state_with(google, store.clone(), config);
        let app = aim_api::router(state);
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        App { base: format!("http://{addr}/api/v1"), client: reqwest::Client::new(), store, dir }
    }

    async fn send(&self, method: M, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut r = self.client.request(method, format!("{}{path}", self.base));
        if let Some(b) = body {
            r = r.json(&b);
        }
        let r = r.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn ok(&self, method: M, path: &str, body: Value) -> Value {
        let body = (method != M::GET && method != M::DELETE).then_some(body);
        let (status, value) = self.send(method, path, body).await;
        assert!((200..300).contains(&status), "{path} -> {status}: {value}");
        value
    }

    /// Wait until the sync screen says something is so.
    async fn until(&self, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..400 {
            let v = self.ok(M::GET, "/sync", json!(null)).await;
            if ready(&v) {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never {what}: {}", self.ok(M::GET, "/sync", json!(null)).await);
    }

    async fn idle(&self) -> Value {
        self.until("idle", |v| v["running"] == false && v["reconciling"] == false).await
    }

    async fn connect(&self, google: &FakeGoogle, name: &str) {
        self.ok(M::POST, "/sync/settings", json!({ "device_name": name })).await;
        let v = self.ok(M::POST, "/sync/connect", json!({})).await;
        assert!(google.answer(v["sign_in"]["code"].as_str().unwrap(), true));
        self.until("connected", |v| {
            v["connected"] == true
                && v["sign_in"].is_null()
                && v["needs_sign_in"] == false
                && !v["last"].is_null()
        })
        .await;
        self.idle().await;
    }

    async fn sync(&self) -> Value {
        self.ok(M::POST, "/sync/run", json!({})).await;
        let v = self.idle().await;
        v["last"]["ended"].clone()
    }

    fn learn(&self, subject: &str, outcome: FindingOutcome, claim: &str, at: &str) {
        let finding = Finding {
            subject: subject.into(),
            outcome,
            claim: claim.into(),
            evidence: format!("read from {VIN}"),
            authority: "measured_this_session".into(),
            observed_at: at.into(),
            session_id: None,
        };
        self.store.record_finding(VIN, &finding).unwrap();
    }

    async fn subject(&self, subject: &str) -> Value {
        let v = self.ok(M::GET, &format!("/knowledge?vin={VIN}"), json!(null)).await;
        let all = v["subjects"].as_array().unwrap();
        all.iter().find(|s| s["subject"] == subject).cloned().unwrap()
    }
}

fn shown(subject: &Value) -> Vec<&str> {
    let all = subject["shown"].as_array().unwrap();
    all.iter().map(|f| f["claim"].as_str().unwrap()).collect()
}

/// A model that answers what it is told to, and keeps what it was asked.
#[derive(Clone, Default)]
struct Model(Arc<Mutex<(Vec<String>, String)>>);

impl Model {
    async fn start() -> (Model, String) {
        async fn chat(State(m): State<Model>, Json(body): Json<Value>) -> Json<Value> {
            let mut m = m.0.lock().unwrap();
            m.0.push(body.to_string());
            Json(json!({
                "id": "1", "model": "stand-in",
                "choices": [{ "index": 0, "finish_reason": "stop",
                              "message": { "role": "assistant", "content": m.1 } }],
                "usage": { "prompt_tokens": 1, "completion_tokens": 1 },
            }))
        }
        let model = Model::default();
        let app = Router::new()
            .route("/v1/chat/completions", post(chat))
            .route("/chat/completions", post(chat))
            .with_state(model.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (model, at)
    }

    fn says(&self, answer: &str) {
        self.0.lock().unwrap().1 = answer.into();
    }

    fn asked(&self) -> Vec<String> {
        self.0.lock().unwrap().0.clone()
    }
}

#[tokio::test]
async fn two_apps_end_up_knowing_the_same_and_the_model_settles_what_is_clear() {
    let google = google().await;
    let (phone, desk) = (App::start(&google).await, App::start(&google).await);
    let (model, at) = Model::start().await;

    // Before anything is connected, nothing is sent and the screen says why.
    let v = phone.ok(M::GET, "/sync", json!(null)).await;
    assert_eq!((&v["available"], &v["connected"]), (&json!(true), &json!(false)));
    assert_eq!(phone.send(M::POST, "/sync/run", Some(json!({}))).await.0, 409);
    assert!(google.files().is_empty());

    // A real visit on the phone: the simulated truck, connected and left.
    phone.ok(M::POST, "/adapter/connect", json!({ "transport": "simulator" })).await;
    phone.ok(M::POST, "/vehicles/identify", json!({})).await;
    phone.ok(M::POST, "/adapter/disconnect", json!({})).await;

    phone.learn(MODULES, FindingOutcome::Observed, "12 modules answer", "2026-12-20T10:00:00Z");
    desk.learn(MODULES, FindingOutcome::Observed, "40 modules answer", "2026-12-01T10:00:00Z");
    phone.connect(&google, "Pixel 9").await;
    desk.connect(&google, "Garage laptop").await;
    phone.sync().await;

    for app in [&phone, &desk] {
        let s = app.subject(MODULES).await;
        assert_eq!(shown(&s), ["12 modules answer", "40 modules answer"]);
        assert_eq!(s["standing"], "open");
    }
    assert_eq!(desk.ok(M::GET, "/garage", json!(null)).await["cars"].as_array().unwrap().len(), 1);
    let v = desk.ok(M::GET, "/sync", json!(null)).await;
    assert_eq!(v["account"], "someone@example.com");
    assert_eq!(v["devices"].as_array().unwrap().len(), 2);
    assert_eq!(v["reconciled"]["open"], 1, "{v}");
    assert!(v["reconciled"]["problem"].as_str().unwrap().contains("No AI model"), "{v}");
    assert!(!v.to_string().contains("refresh-"), "the sign-in is never shown: {v}");

    // The desk gets a model. It is asked once, without the VIN.
    desk.ok(
        M::POST,
        "/settings/providers",
        json!({ "kind": "openai_compatible", "label": "Stand-in", "model": "m", "base_url": at,
                "api_key": "k" }),
    )
    .await;
    model.says(
        r#"{"answers":[{"question":"Q1","action":"fuller","facts":["B","A"],
            "reason":"The scan on 1 December reached 40 modules."}]}"#,
    );
    desk.sync().await;
    let s = desk.subject(MODULES).await;
    assert_eq!((shown(&s), &s["standing"]), (vec!["40 modules answer"], &json!("settled")));
    assert_eq!(s["earlier"][0]["claim"], "12 modules answer");
    assert_eq!(s["earlier"][0]["why"], "The scan on 1 December reached 40 modules.");
    let asked = model.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("12 modules answer") && !asked[0].contains(VIN), "{}", asked[0]);

    // The phone has no model and gets the decision all the same.
    desk.sync().await;
    phone.sync().await;
    assert_eq!(shown(&phone.subject(MODULES).await), ["40 modules answer"]);

    // Undone on the phone, undone on the desk.
    let decision = phone.subject(MODULES).await["earlier"][0]["decision"].clone();
    phone.ok(M::POST, "/knowledge/undo", json!({ "decision": decision })).await;
    model.says("no idea");
    phone.sync().await;
    desk.sync().await;
    assert_eq!(desk.subject(MODULES).await["standing"], "open");

    // Nothing left lying about beside the settings.
    let left = std::fs::read_dir(desk.dir.path().join("sync-work")).map(|d| d.count());
    assert_eq!(left.unwrap_or(0), 0);
}

/// "Works" and "does nothing": the model may say which it believes, and only
/// the person settles it.
#[tokio::test]
async fn a_real_contradiction_is_put_to_the_person() {
    let google = google().await;
    let app = App::start(&google).await;
    let (model, at) = Model::start().await;
    app.ok(
        M::POST,
        "/settings/providers",
        json!({ "kind": "openai_compatible", "label": "Stand-in", "model": "m", "base_url": at,
                "api_key": "k" }),
    )
    .await;
    app.learn(FOLD, FindingOutcome::Established, "folds the mirrors", "2026-12-01T10:00:00Z");
    app.learn(FOLD, FindingOutcome::RuledOut, "does nothing", "2026-12-20T10:00:00Z");
    model.says(
        r#"{"answers":[{"question":"Q1","action":"changed","facts":["A","B"],
            "reason":"The later test did nothing."}]}"#,
    );
    // Nothing was connected: this is the button, not a sync.
    let r = app.ok(M::POST, "/knowledge/reconcile", json!({})).await;
    assert_eq!((&r["settled"], &r["asking"], &r["open"]), (&json!(0), &json!(1), &json!(0)));
    let q = app.ok(M::GET, "/knowledge/questions", json!(null)).await;
    let q = &q["questions"][0];
    assert_eq!(q["subject"]["shown"].as_array().unwrap().len(), 2);
    assert_eq!(q["suggests"], q["subject"]["shown"][0]["id"]);
    assert_eq!(q["reason"], "The later test did nothing.");

    // The person knows better.
    let keep = q["subject"]["shown"][1]["id"].clone();
    let body = json!({ "vin": VIN, "subject": FOLD, "choice": "keep", "fact": keep });
    let r = app.ok(M::POST, "/knowledge/decide", body).await;
    assert_eq!(shown(&r["subject"]), ["folds the mirrors"]);
    let q = app.ok(M::GET, "/knowledge/questions", json!(null)).await;
    assert_eq!(q, json!({ "questions": [], "open": 0 }));

    // Changed their mind: they are both true, one of them only sometimes.
    let s = app.subject(FOLD).await;
    app.ok(M::POST, "/knowledge/undo", json!({ "decision": s["decision"]["id"] })).await;
    let mut body = json!({ "vin": VIN, "subject": FOLD, "choice": "both", "conditions": {} });
    body["conditions"][keep.as_str().unwrap()] = json!("the key is out");
    let r = app.ok(M::POST, "/knowledge/decide", body).await;
    assert_eq!(r["subject"]["standing"], "settled");
    assert_eq!(r["subject"]["shown"][1]["condition"], "the key is out");

    for wrong in [
        json!({ "vin": VIN, "subject": FOLD, "choice": "keep" }),
        json!({ "vin": VIN, "subject": FOLD, "choice": "hide", "fact": "nope" }),
        json!({ "vin": VIN, "subject": "no.such", "choice": "leave" }),
    ] {
        let (status, _) = app.send(M::POST, "/knowledge/decide", Some(wrong.clone())).await;
        assert!((400..500).contains(&status), "{wrong}");
    }
}

#[tokio::test]
async fn a_connected_car_holds_an_automatic_sync_and_not_one_that_was_asked_for() {
    let google = google().await;
    let app = App::start(&google).await;
    app.connect(&google, "Pixel 9").await;
    app.ok(M::POST, "/adapter/connect", json!({ "transport": "simulator" })).await;
    app.ok(M::POST, "/vehicles/identify", json!({})).await;
    let ended = app.sync().await;
    assert_eq!(ended["done"]["knowledge_sent"], true, "{ended}");
    assert_eq!(ended["done"]["sessions_sent"], 0, "the one being recorded waits: {ended}");
    app.ok(M::POST, "/adapter/disconnect", json!({})).await;
    assert_eq!(app.sync().await["done"]["sessions_sent"], 1);
}

#[tokio::test]
async fn access_taken_away_and_disconnecting_are_told_apart() {
    let google = google().await;
    let app = App::start(&google).await;
    app.connect(&google, "Pixel 9").await;
    google.remove_access();
    let ended = app.sync().await;
    assert!(ended["failed"]["why"].as_str().unwrap().contains("Connect again"), "{ended}");
    let v = app.ok(M::GET, "/sync", json!(null)).await;
    assert_eq!((&v["connected"], &v["needs_sign_in"]), (&json!(true), &json!(true)));
    // Connecting again is all it takes.
    app.connect(&google, "Pixel 9").await;
    assert_eq!(app.ok(M::GET, "/sync", json!(null)).await["needs_sign_in"], false);

    let v = app.ok(M::POST, "/sync/disconnect", json!({})).await;
    assert_eq!((&v["connected"], &v["account"]), (&json!(false), &json!(null)));
    let saved = std::fs::read_to_string(app.dir.path().join("providers.json")).unwrap();
    assert!(!saved.contains("refresh-"), "{saved}");
    assert!(google.files().iter().any(|f| !f.trashed), "what is in the Drive is left there");
}

#[tokio::test]
async fn a_sign_in_can_be_called_off_and_details_are_checked() {
    let google = google().await;
    let app = App::start(&google).await;
    let v = app.ok(M::POST, "/sync/connect", json!({})).await;
    let code = v["sign_in"]["code"].as_str().unwrap().to_string();
    let v = app.ok(M::DELETE, "/sync/connect", json!(null)).await;
    assert!(v["sign_in"].is_null());
    google.answer(&code, true);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(app.ok(M::GET, "/sync", json!(null)).await["connected"], false);

    let v = app.ok(M::POST, "/sync/connect", json!({})).await;
    google.answer(v["sign_in"]["code"].as_str().unwrap(), false);
    let v = app.until("refused", |v| !v["sign_in_problem"].is_null()).await;
    assert_eq!(v["sign_in_problem"], "Access was not given.");

    for wrong in [
        json!({ "client_id": "not a client", "client_secret": "s" }),
        json!({ "client_id": "1.apps.googleusercontent.com" }),
        json!({ "device_name": "x".repeat(61) }),
    ] {
        assert_eq!(app.send(M::POST, "/sync/settings", Some(wrong)).await.0, 400);
    }
    let own = json!({ "client_id": "1.apps.googleusercontent.com", "client_secret": "hush" });
    let v = app.ok(M::POST, "/sync/settings", own).await;
    assert_eq!(v["client_source"], "settings");
    assert!(!v.to_string().contains("hush"));
    let v = app.ok(M::POST, "/sync/settings", json!({ "client_id": "" })).await;
    assert_eq!(v["client_source"], "environment");
}
