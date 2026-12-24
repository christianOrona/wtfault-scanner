//! *Ask* with photos and videos, through the real HTTP surface.
//!
//! Only openrouter.ai is stubbed, by a server on a local port that answers
//! with the catalogue recorded on 2026-09-28 and keeps what it was sent. No
//! vehicle is connected in any of these: showing the assistant a leak must not
//! need one.
//!
//! What this cannot show is that a real model describes a real picture well.

use aim_agent::provider::free_models::{free_tool_models, image_input};
use aim_api::state::{AppState, PersonalityChoice, ServerConfig, TransportChoice};
use aim_decoders::DecoderSet;
use aim_session::SessionStore;
use aim_simulator::ScenarioId;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CATALOGUE: &str =
    include_str!("../../../core/agent/tests/fixtures/openrouter-models-2026-09-28.json");

/// A very small JPEG that says where it was taken, as base64. The middle is
/// `Exif\0\0GPS-33.4484N`.
const PHOTO: &str = "/9j/4QAURXhpZgAAR1BTLTMzLjQ0ODRO/9sABQECA//aAAMJEf8AIv/Z";
/// The same picture with that gone.
const PHOTO_CLEAN: &str = "/9j/2wAFAQID/9oAAwkR/wAi/9k=";

type Seen = Arc<Mutex<Vec<Value>>>;

struct App {
    base: String,
    client: reqwest::Client,
    seen: Seen,
    _dir: tempfile::TempDir,
}

impl App {
    /// The app with OpenRouter set to `model`, and nothing connected.
    async fn start(model: &str) -> App {
        let seen: Seen = Arc::default();
        let fake = Router::new()
            .route("/models", get(|| async { catalogue() }))
            .route("/chat/completions", post(answer))
            .layer(axum::extract::DefaultBodyLimit::disable())
            .with_state(seen.clone());
        let fake_url = serve(fake).await;

        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("session.sqlite")).unwrap();
        let config = ServerConfig {
            default_transport: TransportChoice::Simulator,
            default_port: None,
            default_scenario: ScenarioId::DpfRegen,
            personality: PersonalityChoice::Genuine,
            bind: "127.0.0.1:0".into(),
            simulator_latency: Duration::ZERO,
            online_base: None,
            // A temp path: the test must never read the real provider settings.
            settings_path: dir.path().join("providers.json"),
            profiles_dir: Some(dir.path().join("profiles")),
            replay: None,
            simulated_vehicle: Default::default(),
            calibrations_dir: Some(dir.path().join("calibrations")),
            handoff: None,
        };
        let state = AppState::new(store, DecoderSet::generic_obd().unwrap(), config);
        let base = format!("{}/api/v1", serve(aim_api::router(state)).await);
        let app = App { base, client: reqwest::Client::new(), seen, _dir: dir };

        let provider = json!({"kind": "openrouter", "label": "OpenRouter", "model": model,
                              "base_url": fake_url});
        let (status, added) = app.post("/settings/providers", provider).await;
        assert_eq!(status, 200, "{added}");
        // Through the environment, so this machine's keychain is not touched.
        let id = added["added"].as_str().unwrap().to_ascii_uppercase();
        let id: String =
            id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        std::env::set_var(format!("AIM_PROVIDER_KEY_{id}"), "sk-or-v1-test-not-a-real-key");
        app
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.client.post(format!("{}{path}", self.base)).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn ask(&self, messages: Value) -> (u16, Value) {
        self.post("/agent/messages", json!({ "messages": messages })).await
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let r = self.client.get(format!("{}{path}", self.base)).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    /// Ask as the page does, to be kept in `chat` as question and answer `n`.
    async fn ask_kept(&self, chat: &str, n: u32, message: Value, replaces: &[&str]) -> Value {
        let keep = json!({"chat_id": chat, "question_id": format!("turn_q_{n}"),
                          "answer_id": format!("turn_a_{n}"), "text": message["content"],
                          "replaces": replaces});
        let body = json!({"messages": [message], "keep": keep});
        let (status, reply) = self.post("/agent/messages", body).await;
        assert_eq!(status, 200, "{reply}");
        reply["kept"].clone()
    }

    async fn words(&self, chat: &str) -> Vec<String> {
        let (_, c) = self.get(&format!("/chats/{chat}")).await;
        let turns = c["turns"].as_array().cloned().unwrap_or_default();
        turns.iter().map(|t| t["content"].as_str().unwrap().to_string()).collect()
    }

    fn last_request(&self) -> Value {
        self.seen.lock().unwrap().last().expect("a model was asked").clone()
    }
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn answer(State(seen): State<Seen>, Json(body): Json<Value>) -> Json<Value> {
    let model = body["model"].clone();
    // "keep reading" is answered slowly, and with a tool to run every time.
    let keeps_reading = body["messages"].to_string().contains("keep reading");
    seen.lock().unwrap().push(body);
    if keeps_reading {
        tokio::time::sleep(Duration::from_millis(300)).await;
        return Json(json!({"model": model, "usage": {},
            "choices": [{"index": 0, "finish_reason": "tool_calls",
                         "message": {"role": "assistant", "content": null, "tool_calls": [
                             {"id": "c1", "type": "function",
                              "function": {"name": "read_dtcs", "arguments": "{}"}}]}}]}));
    }
    Json(json!({"model": model, "usage": {},
        "choices": [{"index": 0, "finish_reason": "stop",
                     "message": {"role": "assistant",
                                 "content": "In your photo this looks like a wet hose."}}]}))
}

fn photo(text: &str) -> Value {
    json!({"role": "user", "content": text, "attachments": [{"kind": "photo", "data": PHOTO}]})
}

/// The recorded catalogue, with the free model Automatic would pick first made
/// unable to see. In the recording it can, and then choosing by sight and not
/// choosing at all would look the same.
fn catalogue() -> String {
    let first = free_tool_models(CATALOGUE).unwrap()[0].id.clone();
    let mut list: Value = serde_json::from_str(CATALOGUE).unwrap();
    for m in list["data"].as_array_mut().unwrap() {
        if m["id"] == first.as_str() {
            m["architecture"]["input_modalities"] = json!(["text"]);
        }
    }
    list.to_string()
}

/// The free models as Automatic ranks them, and whether each takes an image.
fn free_models() -> Vec<(String, bool)> {
    let sees = image_input(&catalogue());
    free_tool_models(&catalogue())
        .unwrap()
        .into_iter()
        .map(|m| (m.id.clone(), sees[&m.id]))
        .collect()
}

#[tokio::test]
async fn a_photo_reaches_a_free_model_that_can_see_without_where_it_was_taken() {
    let app = App::start("auto:free").await;
    let (status, reply) = app.ask(json!([photo("What is this?")])).await;
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["text"], "In your photo this looks like a wet hose.");

    let sent = app.last_request();
    let ranked = free_models();
    assert!(!ranked[0].1);
    let best_that_sees = &ranked.iter().find(|m| m.1).unwrap().0;
    assert_eq!(sent["model"], best_that_sees.as_str());

    let parts = sent["messages"].as_array().unwrap().last().unwrap()["content"].clone();
    assert_eq!(parts[0]["text"], "What is this?");
    assert!(parts[1]["text"].as_str().unwrap().contains("attached this photo"), "{parts}");
    let url = format!("data:image/jpeg;base64,{PHOTO_CLEAN}");
    assert_eq!(parts[2], json!({"type": "image_url", "image_url": {"url": url}}));
}

#[tokio::test]
async fn a_video_arrives_as_stills_in_order() {
    let app = App::start("auto:free").await;
    let video = json!({"role": "user", "content": "", "attachments": [
        {"kind": "video", "seconds": 12.0, "stills": vec![PHOTO; 8]}]});
    let (status, reply) = app.ask(json!([video])).await;
    assert_eq!(status, 200, "{reply}");
    let parts =
        app.last_request()["messages"].as_array().unwrap().last().unwrap()["content"].clone();
    let parts = parts.as_array().unwrap();
    assert!(parts[0]["text"].as_str().unwrap().contains("8 stills from 12 seconds"));
    assert_eq!(parts.len(), 9);
    assert!(parts[1..].iter().all(|p| p["type"] == "image_url"));
}

#[tokio::test]
async fn a_model_that_cannot_see_says_so_and_then_carries_on() {
    let blind = free_models().into_iter().find(|m| !m.1).unwrap().0;
    let app = App::start(&blind).await;
    let (status, refused) = app.ask(json!([photo("What is this?")])).await;
    assert!(status >= 400, "{refused}");
    let said = refused.to_string();
    assert!(said.contains("model_cannot_see") && said.contains(&blind), "{said}");
    assert!(app.seen.lock().unwrap().is_empty(), "nothing was sent to it");

    // The picture is still in the conversation, and a plain question works.
    let next =
        json!([photo("What is this?"), {"role": "user", "content": "What does P2463 mean?"}]);
    let (status, reply) = app.ask(next).await;
    assert_eq!(status, 200, "{reply}");
    let sent = app.last_request().to_string();
    assert!(!sent.contains("image_url"), "{sent}");
    assert!(sent.contains("no longer attached"), "{sent}");
}

#[tokio::test]
async fn what_is_not_a_picture_from_the_person_is_refused() {
    let app = App::start("auto:free").await;
    let with = |role: &str, attachments: Value| json!([{"role": role, "content": "look", "attachments": attachments}]);
    let one = json!({"kind": "photo", "data": PHOTO});
    for (bad, why) in [
        (with("assistant", json!([one])), "only the person"),
        (with("user", json!(vec![one.clone(); 9])), "8 pictures at most"),
        (
            with("user", json!([{"kind": "photo", "data": "bm90IGEganBlZw=="}])),
            "not a complete JPEG",
        ),
        (with("user", json!([{"kind": "video", "seconds": 3.0, "stills": []}])), "nothing in it"),
    ] {
        let (status, body) = app.ask(bad).await;
        assert_eq!(status, 400, "{body}");
        assert!(body.to_string().contains(why), "{why}: {body}");
    }
    assert!(app.seen.lock().unwrap().is_empty());
}

/// A full set of real photos is far over the default two megabyte limit.
#[tokio::test]
async fn eight_large_pictures_fit_in_one_request() {
    use base64::Engine as _;
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02];
    jpeg.extend(vec![0x11; 2 * 1024 * 1024 - 8]);
    jpeg.extend([0xFF, 0xD9]);
    let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
    let app = App::start("auto:free").await;
    let video = json!({"kind": "video", "seconds": 15.0, "stills": vec![data; 8]});
    let (status, reply) =
        app.ask(json!([{"role": "user", "content": "look", "attachments": [video]}])).await;
    assert_eq!(status, 200, "{reply}");
}

/// Stop closes the connection, and that has to reach the model: a turn nobody
/// waits for would go on spending the day's free requests.
#[tokio::test]
async fn stopping_asks_the_model_nothing_more() {
    let app = App::start("auto:free").await;
    let asked = json!({"messages": [{"role": "user", "content": "keep reading"}]});
    let stopped = app
        .client
        .post(format!("{}/agent/messages", app.base))
        .json(&asked)
        .timeout(Duration::from_millis(800))
        .send()
        .await;
    assert!(stopped.is_err(), "it was still working");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let by_then = app.seen.lock().unwrap().len();
    assert!(by_then >= 2, "it was going round: {by_then}");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(app.seen.lock().unwrap().len(), by_then);
}

/// The page has to be able to say where a picture is about to go.
#[tokio::test]
async fn the_status_says_where_the_model_runs() {
    let app = App::start("auto:free").await;
    let status: Value =
        app.client.get(format!("{}/agent", app.base)).send().await.unwrap().json().await.unwrap();
    assert!(["this_machine", "your_network", "somebody_else"]
        .contains(&status["provider"]["runs_on"].as_str().unwrap()));
}

fn text(words: &str) -> Value {
    json!({"role": "user", "content": words})
}

const ANSWER: &str = "In your photo this looks like a wet hose.";

#[tokio::test]
async fn a_chat_is_kept_without_its_photo_and_filed_under_the_car_that_comes() {
    let app = App::start("auto:free").await;
    assert_eq!(app.ask_kept("chat_one", 1, photo("What is this?"), &[]).await, true);
    // Not asked for, not kept.
    app.ask(json!([text("Something else")])).await;

    let (_, list) = app.get("/chats").await;
    let chats = list["chats"].as_array().unwrap();
    assert_eq!(chats.len(), 1, "{list}");
    assert_eq!(chats[0]["title"], "What is this?");
    assert_eq!((&chats[0]["has_car"], &chats[0]["can_continue"]), (&json!(false), &json!(true)));
    let (_, chat) = app.get("/chats/chat_one").await;
    assert_eq!(
        (&chat["turns"][0]["photos"], &chat["turns"][1]["role"]),
        (&json!(1), &json!("assistant"))
    );
    assert_eq!(app.words("chat_one").await, ["What is this?", ANSWER]);
    assert!(!chat.to_string().contains(&PHOTO_CLEAN[..12]), "the photo is not kept");

    let connect = json!({"transport": "simulator", "scenario": "dpf_regen"});
    assert_eq!(app.post("/adapter/connect", connect).await.0, 200);
    app.post("/vehicles/identify", json!({})).await;
    app.ask_kept("chat_one", 2, text("And on my truck?"), &[]).await;
    let (_, list) = app.get("/chats").await;
    let chat = &list["chats"][0];
    assert_eq!((&chat["has_car"], &chat["this_car"]), (&json!(true), &json!(true)), "{chat}");
    assert!(chat["car"].as_str().is_some_and(|c| !c.is_empty()), "{chat}");
    assert!(chat.get("vin").is_none());
}

#[tokio::test]
async fn a_question_asked_again_replaces_the_old_one_until_that_is_undone() {
    let app = App::start("auto:free").await;
    app.ask_kept("chat_one", 1, text("Wat?"), &[]).await;
    app.ask_kept("chat_one", 2, text("What?"), &["turn_q_1", "turn_a_1"]).await;
    assert_eq!(app.words("chat_one").await, ["What?", ANSWER]);
    let undo = json!({"show": ["turn_q_1", "turn_a_1"], "hide": ["turn_q_2", "turn_a_2"]});
    assert_eq!(app.post("/chats/chat_one/turns", undo).await.0, 200);
    assert_eq!(app.words("chat_one").await, ["Wat?", ANSWER]);
}

#[tokio::test]
async fn a_question_nobody_answered_is_still_there_to_ask_again() {
    let app = App::start("auto:free").await;
    let keep = json!({"chat_id": "chat_one", "question_id": "turn_q_1", "answer_id": "turn_a_1",
                      "text": "keep reading"});
    let stopped = app
        .client
        .post(format!("{}/agent/messages", app.base))
        .json(&json!({"messages": [text("keep reading")], "keep": keep}))
        .timeout(Duration::from_millis(700))
        .send()
        .await;
    assert!(stopped.is_err());
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(app.words("chat_one").await, ["keep reading"]);
}

#[tokio::test]
async fn a_deleted_chat_is_gone_and_what_is_asked_in_it_is_still_answered() {
    let app = App::start("auto:free").await;
    app.ask_kept("chat_one", 1, text("Hello?"), &[]).await;
    let url = format!("{}/chats/chat_one", app.base);
    assert_eq!(app.client.delete(&url).send().await.unwrap().status(), 200);
    assert_eq!(app.client.delete(&url).send().await.unwrap().status(), 404);
    assert_eq!(app.get("/chats/chat_one").await.0, 404);
    assert_eq!(app.ask_kept("chat_one", 2, text("Still there?"), &[]).await, false);
    assert_eq!(app.get("/chats").await.1["chats"], json!([]));
}
