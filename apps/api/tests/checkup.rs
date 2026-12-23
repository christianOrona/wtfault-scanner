//! The checkup that runs on connecting, through the real HTTP surface against
//! the virtual vehicles.
//!
//! What is stubbed is the outside world: a small server on a local port answers
//! for NHTSA and GitHub with recorded replies, and writes down everything it is
//! asked, which is how the tests know what would have left the computer.

use aim_api::state::{
    AppState, PersonalityChoice, ServerConfig, SimulatedVehicle, TransportChoice,
};
use aim_decoders::DecoderSet;
use aim_session::SessionStore;
use aim_simulator::ScenarioId;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const VIN: &str = "1FT7W2BT6KEC00001";
const VPIC: &str = include_str!("../../../core/decoders/tests/fixtures/vpic/ford-f250-2019.json");
const RECALLS: &str =
    include_str!("../../../core/decoders/tests/fixtures/recalls/ford-f-250-2019.json");
const RECALLS_SD: &str =
    include_str!("../../../core/decoders/tests/fixtures/recalls/ford-f-250-sd-2019.json");
/// Two entries of OBDb's Ford-F-250 set, and one for a module this truck has
/// not got, which must never be asked.
const SIGNALS: &str = r#"{"commands":[
    {"hdr":"7C7","rax":"7CF","cmd":{"22":"DD01"},"signals":[
        {"id":"ELSEWHERE_ODO","name":"Odometer","suggestedMetric":"odometer",
         "fmt":{"len":24,"unit":"kilometers"}}]},
    {"hdr":"760","rax":"768","cmd":{"22":"DD01"},"signals":[
        {"id":"F250_ABS_ODO","name":"Odometer","suggestedMetric":"odometer",
         "fmt":{"len":24,"max":16777215,"nullmin":0,"unit":"kilometers"}}]},
    {"hdr":"760","rax":"768","cmd":{"22":"4028"},"signals":[
        {"id":"F250_12V_SOC","name":"State of charge",
         "suggestedMetric":"starterBatteryStateOfCharge",
         "fmt":{"len":8,"max":100,"unit":"percent"}}]}
]}"#;

type Asked = Arc<Mutex<Vec<String>>>;

async fn outside(State(asked): State<Asked>, uri: Uri) -> Response {
    let url = uri.to_string();
    asked.lock().unwrap().push(url.clone());
    let body = if url.contains("/DecodeVinValues/") {
        VPIC
    } else if url.contains("/OBDb/Ford-F-250/") {
        SIGNALS
    } else if url.contains("model=F-250%20SD") {
        RECALLS_SD
    } else if url.contains("model=F-250&") {
        RECALLS
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };
    ([("content-type", "application/json")], body).into_response()
}

struct Harness {
    base: String,
    client: reqwest::Client,
    asked: Asked,
    store: SessionStore,
    dir: tempfile::TempDir,
}

struct Setup {
    vehicle: SimulatedVehicle,
    online: bool,
    latency: Duration,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { vehicle: SimulatedVehicle::F250, online: true, latency: Duration::ZERO }
    }
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

impl Harness {
    async fn start(setup: Setup) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("session.sqlite")).unwrap();
        let asked: Asked = Arc::default();
        let world = serve(Router::new().fallback(outside).with_state(asked.clone())).await;
        let config = ServerConfig {
            default_transport: TransportChoice::Simulator,
            default_port: None,
            default_scenario: ScenarioId::Healthy,
            personality: PersonalityChoice::Clone,
            bind: String::new(),
            simulator_latency: setup.latency,
            settings_path: dir.path().join("providers.json"),
            profiles_dir: Some(dir.path().join("profiles")),
            replay: None,
            simulated_vehicle: setup.vehicle,
            calibrations_dir: None,
            handoff: None,
            // Port 9 has nobody at it: refused at once, as with no network.
            online_base: Some(if setup.online { world } else { "http://127.0.0.1:9".into() }),
        };
        let state = AppState::new(store.clone(), DecoderSet::generic_obd().unwrap(), config);
        let base = format!("{}/api/v1", serve(aim_api::router(state)).await);
        Harness { base, client: reqwest::Client::new(), asked, store, dir }
    }

    async fn send(&self, method: reqwest::Method, path: &str, body: Value) -> Value {
        let r = self
            .client
            .request(method, format!("{}{path}", self.base))
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = r.status();
        let body: Value = r.json().await.unwrap();
        assert!(status.is_success(), "{path} -> {status}: {body}");
        body
    }

    async fn post(&self, path: &str, body: Value) -> Value {
        self.send(reqwest::Method::POST, path, body).await
    }

    async fn status(&self) -> Value {
        self.send(reqwest::Method::GET, "/checkup", json!({})).await
    }

    async fn until(&self, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..600 {
            let now = self.status().await;
            if ready(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never {what}: {}", self.status().await);
    }

    /// Connect, run a checkup to its end and return it.
    async fn visit(&self) -> Value {
        let connected = self.post("/adapter/connect", json!({})).await;
        assert_eq!(connected["success"], true, "{connected}");
        self.post("/checkup", json!({})).await;
        self.until("finished", |s| s["running"] == false).await
    }

    async fn leave(&self) {
        self.post("/adapter/disconnect", json!({})).await;
    }
}

fn step<'a>(run: &'a Value, id: &str) -> &'a Value {
    run["steps"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()
}

fn codes(run: &Value) -> Vec<&str> {
    let issues = run["summary"]["issues"].as_array().unwrap();
    issues.iter().map(|i| i["code"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn connecting_ends_in_one_answer_without_a_model() {
    let h = Harness::start(Setup::default()).await;
    let run = h.visit().await;

    assert_eq!(run["problem"], Value::Null, "{run}");
    for id in ["identify", "lookup", "codes", "computers", "extras"] {
        assert_eq!(step(&run, id)["state"], "done", "{id}: {run}");
    }
    assert_eq!(run["name"]["text"], "2019 Ford F-250");
    assert_eq!(run["name"]["detail"], "6.7 L V8, Diesel, 4WD");

    // The engine is clean and another computer is not, which one screen used
    // to report as "nothing has gone wrong".
    let summary = &run["summary"];
    assert_eq!(summary["complete"], true);
    assert_eq!(summary["headline"]["text"], "1 active problem, 1 old note");
    assert_eq!(codes(&run), ["C0035-00", "U0121-87"]);
    assert!(!summary["issues"][0]["advice"]["steps"].as_array().unwrap().is_empty());

    // Both names NHTSA files this truck under, and each campaign once.
    assert_eq!(run["recalls"]["filed_under"], json!(["F-250", "F-250 SD"]));
    assert_eq!(run["recalls"]["recalls"].as_array().unwrap().len(), 8);

    // The one community reading this truck answers, in this app's unit.
    let extras = run["extras"].as_array().unwrap();
    assert_eq!(extras.len(), 1, "{run}");
    assert_eq!(extras[0]["id"], "odometer");
    assert_eq!(extras[0]["value"], 157_473.0);
    assert_eq!(extras[0]["unit"], "km");
    assert_eq!(extras[0]["verification"], "unverified");
}

/// Three services are asked, and not one of them could say which truck it was.
#[tokio::test]
async fn nothing_that_leaves_names_the_vehicle() {
    let h = Harness::start(Setup::default()).await;
    h.visit().await;
    let asked = h.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert!(asked[0].contains("/DecodeVinValues/1FT7W2BT6KE?"), "{asked:?}");
    let serial = &VIN[11..];
    assert!(asked.iter().all(|url| !url.contains(serial)), "{asked:?}");
}

/// Back in the car the next morning: a short look, so live data is free for
/// the drive, with what the last full checkup found still on screen.
#[tokio::test]
async fn a_car_checked_lately_gets_a_short_look() {
    let h = Harness::start(Setup::default()).await;
    let first = h.visit().await;
    h.leave().await;
    let before = h.asked.lock().unwrap().len();

    let run = h.visit().await;
    assert_eq!(step(&run, "computers")["state"], "skipped", "{run}");
    assert_eq!(step(&run, "computers")["detail"], "Done within the last day");
    assert_eq!(run["summary"]["complete"], false);
    assert_eq!(run["last_full"], first["summary"]["taken_at"]);
    assert_eq!(codes(&run), ["C0035-00", "U0121-87"]);
    assert_eq!(run["summary"]["headline"]["text"], first["summary"]["headline"]["text"]);
    // Both are on the bus the short look covers, so they were read again.
    assert_eq!(run["summary"]["issues"][0]["read_earlier"], Value::Null);
    // What answered last time is read again, and nothing is looked up twice.
    assert_eq!(run["extras"][0]["value"], 157_473.0, "{run}");
    assert_eq!(h.asked.lock().unwrap().len(), before);

    // Asked for, it is done whatever was done before.
    h.post("/checkup", json!({ "everything": true })).await;
    let full = h.until("finished", |s| s["running"] == false).await;
    assert_eq!(step(&full, "computers")["state"], "done");
    assert!(full["summary"]["issues"].as_array().unwrap().iter().all(|i| i["new"] == false));
}

/// The next week: every computer again, and only the ones there are. Searching
/// for others is most of what makes this slow, and it is for the button and for
/// once in a while.
#[tokio::test]
async fn a_later_checkup_asks_the_computers_it_knows() {
    let h = Harness::start(Setup::default()).await;
    let first = h.visit().await;
    h.leave().await;
    let aged = |days: i64, field: Option<&str>| {
        let vin = first["identify"]["data"]["vin"].as_str().unwrap();
        let (taken_at, body) = h.store.checkup(vin).unwrap().unwrap();
        let then = aim_types::now().unix_millis() - i128::from(days) * 86_400_000;
        let then = aim_types::Timestamp::from_unix_millis(then).to_rfc3339();
        let mut body: Value = serde_json::from_str(&body).unwrap();
        body["summary"]["taken_at"] = json!(then);
        if let Some(field) = field {
            body[field] = json!(then);
        }
        h.store.store_checkup(vin, &taken_at, &body.to_string()).unwrap();
    };
    let reach = || {
        let session = h.store.list_sessions(1).unwrap()[0].session.id.clone();
        let events = h.store.events_since(&session, 0, 100_000).unwrap();
        let mut scans = events.into_iter().rev().filter_map(|e| match e.kind {
            aim_types::EventKind::ToolInvoked { tool, arguments, .. }
                if tool == "scan_all_modules" =>
            {
                arguments["reach"].as_str().map(String::from)
            }
            _ => None,
        });
        scans.next().expect("a scan")
    };
    assert_eq!(reach(), "everything", "a first visit searches");

    aged(8, None);
    let run = h.visit().await;
    assert_eq!(reach(), "known");
    assert_eq!(step(&run, "computers")["state"], "done", "{run}");
    assert_eq!(step(&run, "computers")["detail"], step(&first, "computers")["detail"]);
    assert_eq!(codes(&run), codes(&first), "and it finds the same");
    assert_eq!(run["summary"]["complete"], true);
    assert!(run["summary"]["issues"].as_array().unwrap().iter().all(|i| i["new"] == false));

    // Pressed, it searches, whatever is known.
    h.post("/checkup", json!({ "everything": true })).await;
    h.until("finished", |s| s["running"] == false).await;
    assert_eq!(reach(), "everything");
    h.leave().await;

    // And by itself once the last search is old.
    aged(91, Some("searched_at"));
    h.visit().await;
    assert_eq!(reach(), "everything");
}

#[tokio::test]
async fn with_no_network_everything_else_still_works() {
    let h = Harness::start(Setup { online: false, ..Default::default() }).await;
    let run = h.visit().await;
    assert_eq!(step(&run, "lookup")["state"], "failed");
    assert_eq!(
        step(&run, "lookup")["detail"],
        "Could not get online. Everything else still works."
    );
    assert_eq!(run["name"]["text"], "2019 Ford Motor Company");
    assert_eq!(codes(&run), ["C0035-00", "U0121-87"]);
    assert_eq!(run["summary"]["complete"], true);
}

#[tokio::test]
async fn turned_off_in_settings_nothing_is_asked() {
    let h = Harness::start(Setup::default()).await;
    let on = h.send(reqwest::Method::GET, "/settings/online", json!({})).await;
    assert_eq!(on["lookup"], true, "on unless somebody turned it off");
    h.post("/settings/online", json!({ "lookup": false })).await;
    let run = h.visit().await;
    assert_eq!(step(&run, "lookup")["state"], "skipped");
    assert_eq!(step(&run, "lookup")["detail"], "Off in Settings");
    assert!(h.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn stopping_frees_the_adapter_and_keeps_what_was_read() {
    let h =
        Harness::start(Setup { latency: Duration::from_millis(15), ..Default::default() }).await;
    h.post("/adapter/connect", json!({})).await;
    h.post("/checkup", json!({})).await;
    // Started twice by an impatient finger, it is still one checkup.
    h.post("/checkup", json!({})).await;
    let during = h.until("sweeping", |s| s["scan"]["asked"].as_u64() > Some(5)).await;
    assert!(during["scan"]["to_ask"].as_u64().unwrap() > 100, "{during}");
    assert_eq!(during["summary"]["complete"], false, "the engine's part is shown already");

    let asked_at = std::time::Instant::now();
    h.send(reqwest::Method::DELETE, "/checkup", json!({})).await;
    let run = h.until("stopped", |s| s["running"] == false).await;
    assert!(asked_at.elapsed() < Duration::from_secs(5));
    assert_eq!(run["scan"], Value::Null);
    assert_eq!(step(&run, "computers")["detail"], "Stopped");
    assert_eq!(run["summary"]["complete"], false);

    // Nothing incomplete is taken for a full checkup, here or by the assistant.
    assert!(h.store.checkup(VIN).unwrap().is_none());
    let last = h.send(reqwest::Method::GET, "/modules/scan-all", json!({})).await;
    assert_eq!(last["scan"], Value::Null, "{last}");
    let read = h.post("/modules/ECU_7E8/read", json!({ "signals": ["engine_rpm"] })).await;
    assert_eq!(read["success"], true, "{read}");
}

/// Asking every computer holds the adapter for minutes, so on the road the
/// drive comes first. Somebody who presses the button anyway gets it.
#[tokio::test]
async fn a_moving_car_is_not_asked_everything() {
    let h = Harness::start(Setup::default()).await;
    h.post("/adapter/connect", json!({ "scenario": "driving" })).await;
    h.post("/checkup", json!({})).await;
    let run = h.until("finished", |s| s["running"] == false).await;
    let computers = step(&run, "computers");
    assert_eq!(computers["state"], "skipped", "{run}");
    assert!(computers["detail"].as_str().unwrap().starts_with("Not while driving"), "{run}");
    assert_eq!(run["summary"]["complete"], false);
    assert!(h.store.checkup(VIN).unwrap().is_none());

    h.post("/checkup", json!({ "everything": true })).await;
    let run = h.until("finished", |s| s["running"] == false).await;
    assert_eq!(step(&run, "computers")["state"], "done", "{run}");
}

#[tokio::test]
async fn disconnecting_halfway_ends_it_and_does_not_wait_for_the_scan() {
    let h =
        Harness::start(Setup { latency: Duration::from_millis(15), ..Default::default() }).await;
    h.post("/adapter/connect", json!({})).await;
    h.post("/checkup", json!({})).await;
    h.until("sweeping", |s| s["scan"]["asked"].as_u64() > Some(5)).await;
    let asked_at = std::time::Instant::now();
    h.leave().await;
    assert!(asked_at.elapsed() < Duration::from_secs(5));
    let run = h.until("ended", |s| s["running"] == false).await;
    assert_eq!(run["scan"], Value::Null);
    assert!(h.store.checkup(VIN).unwrap().is_none());
}

/// Key off: the adapter is there and the car is not.
#[tokio::test]
async fn a_car_that_does_not_answer_is_said_so() {
    let h = Harness::start(Setup::default()).await;
    h.post("/adapter/connect", json!({ "scenario": "bus-silent" })).await;
    h.post("/checkup", json!({})).await;
    let run = h.until("finished", |s| s["running"] == false).await;
    assert_eq!(step(&run, "codes")["state"], "failed", "{run}");
    let why = step(&run, "codes")["detail"].as_str().unwrap();
    assert_eq!(why, "The car did not answer.");
    assert_eq!(run["problem"], why, "the screen says so rather than offering to begin");
    assert_eq!(run["summary"], Value::Null);
    assert!(h.asked.lock().unwrap().is_empty(), "nothing to look up without a VIN");
}

/// Other makes, another addressing scheme, and a car from before CAN.
#[tokio::test]
async fn every_virtual_vehicle_gets_an_answer() {
    for vehicle in [SimulatedVehicle::Odyssey, SimulatedVehicle::Toyota2004] {
        let h = Harness::start(Setup { vehicle, online: false, ..Default::default() }).await;
        let run = h.visit().await;
        assert_eq!(run["problem"], Value::Null, "{vehicle:?}: {run}");
        assert_eq!(run["summary"]["complete"], true, "{vehicle:?}: {run}");
        assert!(run["summary"]["computers"].as_u64() > Some(0), "{vehicle:?}: {run}");
        assert_eq!(run["extras"], json!([]), "{vehicle:?}");
    }
}

#[tokio::test]
async fn a_new_connection_does_not_show_the_last_cars_result() {
    let h = Harness::start(Setup { online: false, ..Default::default() }).await;
    h.visit().await;
    h.leave().await;
    h.post("/adapter/connect", json!({ "vehicle": "odyssey" })).await;
    let now = h.status().await;
    assert_eq!(now["summary"], Value::Null, "{now}");
    assert_eq!(now["running"], false);
}

#[tokio::test]
async fn only_a_picture_is_exported_as_one() {
    let h = Harness::start(Setup::default()).await;
    let send = |name: &str, kind: &str, body: &'static [u8]| {
        self::image(&h, name.to_string(), kind.to_string(), body)
    };
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";
    assert_eq!(send("a.png", "text/plain", PNG).await, 400);
    assert_eq!(send("a.png", "image/png", b"<html>").await, 400);
    assert_eq!(send("a.html", "image/png", PNG).await, 400);
    assert!(h.dir.path().exists());
}

async fn image(h: &Harness, name: String, kind: String, body: &'static [u8]) -> u16 {
    h.client
        .post(format!("{}/export/image?filename={name}", h.base))
        .header("content-type", kind)
        .body(body)
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}
