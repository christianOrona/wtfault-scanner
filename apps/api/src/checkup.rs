//! The checkup that runs when a car is connected.
//!
//! The core runs it and keeps what it found, and a screen only asks how far it
//! has got. A page that is reloaded, or that a phone put to sleep, finds the
//! same checkup where it left it.
//!
//! Each step takes the car for itself and gives it back, so live data and
//! everything else can have a turn in between. The exception is asking every
//! computer, which is one long read. That is why it runs by itself only when
//! it has not been done lately and the car is standing still, and why it can
//! be stopped.

use crate::error::{ApiError, ApiResult};
use crate::lookup::{self, RecallList};
use crate::state::AppState;
use aim_diagnostics::checkup::{summarise, Reads, Summary};
use aim_diagnostics::{DiagnosticService, VehicleName};
use aim_types::{ErrorCode, ToolResult};
use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// How long a complete checkup counts as recent.
const FULL_CHECKUP_LASTS_DAYS: i64 = 7;
/// How long a search for computers holds. A car gets a new one about never, and
/// searching is most of what makes a checkup slow. Until then, the ones it is
/// known to have are asked. Pressing the button searches whatever this says.
const SEARCH_LASTS_DAYS: i64 = 90;
const BY: &str = "user:checkup";

/// Where one step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Not begun.
    Waiting,
    /// Under way.
    Running,
    /// Finished.
    Done,
    /// Not needed, or not possible, this time.
    Skipped,
    /// Tried, and did not work.
    Failed,
}

/// One step of a checkup.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    /// Which step.
    pub id: &'static str,
    /// What it is doing, for a person.
    pub label: &'static str,
    /// Where it stands.
    pub state: StepState,
    /// What came of it.
    pub detail: Option<String>,
}

const STEPS: [(&str, &str); 5] = [
    ("identify", "Finding out which car this is"),
    ("lookup", "Looking it up online"),
    ("codes", "Reading the main computers"),
    ("computers", "Checking every computer"),
    ("extras", "Trying extra readings"),
];

/// A checkup, running or finished.
#[derive(Debug, Clone, Serialize)]
pub struct Run {
    session_id: String,
    running: bool,
    steps: Vec<Step>,
    /// The car's name, as soon as it is known.
    name: Option<VehicleName>,
    /// The VIN read, as the app's other screens take it.
    identify: Option<ToolResult>,
    /// The answer. Filled in after the engine's codes and again at the end.
    summary: Option<Summary>,
    /// Community readings this car answered.
    extras: Vec<Value>,
    recalls: Option<RecallList>,
    /// The last complete checkup of this car before this one.
    last_full: Option<String>,
    /// Why it ended early, when it did.
    problem: Option<String>,
    #[serde(skip)]
    stop: Arc<AtomicBool>,
}

impl Run {
    /// Stop before the next step.
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What is kept of a complete checkup.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    summary: Summary,
    #[serde(default)]
    extras: Vec<Value>,
    /// When every address was last tried. Before this was kept, every complete
    /// checkup did.
    #[serde(default)]
    searched_at: Option<String>,
    /// That search reached the second bus and found nobody there.
    #[serde(default)]
    nothing_on_second_bus: bool,
}

impl Kept {
    fn searched_at(&self) -> &str {
        self.searched_at.as_deref().unwrap_or(&self.summary.taken_at)
    }
}

/// The body of `POST /api/v1/checkup`.
#[derive(Debug, Default, Deserialize)]
pub struct Start {
    /// Ask every computer whatever was done lately. Without it, the checkup
    /// decides.
    #[serde(default)]
    everything: bool,
}

/// `GET /api/v1/checkup`: how far it has got, or what it found.
pub async fn status(State(state): State<AppState>) -> Json<Value> {
    Json(view(&state))
}

fn view(state: &AppState) -> Value {
    let run = state.checkup.lock().ok().and_then(|slot| slot.clone());
    let mut out = match run {
        Some(run) => json!(run),
        None => json!({ "running": false, "steps": [], "summary": null, "extras": [] }),
    };
    out["scan"] = json!(state.scan_progress());
    out["lookup_allowed"] = json!(lookup::allowed(state));
    out
}

/// `POST /api/v1/checkup`: start one. While one is running this answers with
/// that one rather than starting a second.
pub async fn start(
    State(state): State<AppState>,
    body: Option<Json<Start>>,
) -> ApiResult<Json<Value>> {
    let everything = body.map(|Json(b)| b.everything).unwrap_or_default();
    // One at a time. Connecting clears this, so one that is running is always
    // about the car that is connected.
    if state.checkup.lock().is_ok_and(|slot| slot.as_ref().is_some_and(|r| r.running)) {
        return Ok(Json(view(&state)));
    }
    let session = match state.peek_service_now(|s| s.session_id().to_string()).await {
        Ok(session) => session,
        // Busy with something else, which is no reason not to queue behind it.
        Err(e) if e.code() == ErrorCode::AdapterBusy => match state.last_session() {
            Some(known) => Some(known),
            None => state.peek_service(|s| s.session_id().to_string()).await?,
        },
        Err(e) => return Err(e),
    }
    .ok_or_else(ApiError::no_session)?;

    let stop = {
        let mut slot =
            state.checkup.lock().map_err(|_| ApiError::internal("the checkup was poisoned"))?;
        if slot.as_ref().is_some_and(|r| r.running) {
            drop(slot);
            return Ok(Json(view(&state)));
        }
        let stop = Arc::new(AtomicBool::new(false));
        *slot = Some(Run {
            session_id: session.clone(),
            running: true,
            steps: STEPS
                .iter()
                .map(|(id, label)| Step { id, label, state: StepState::Waiting, detail: None })
                .collect(),
            name: None,
            identify: None,
            summary: None,
            extras: Vec::new(),
            recalls: None,
            last_full: None,
            problem: None,
            stop: Arc::clone(&stop),
        });
        stop
    };
    let job = Job { state: state.clone(), session, stop };
    tokio::spawn(async move {
        let ended = job.run(everything).await;
        job.finish(ended.err());
    });
    Ok(Json(view(&state)))
}

/// `DELETE /api/v1/checkup`: stop it. What was read by then is kept.
pub async fn stop(State(state): State<AppState>) -> Json<Value> {
    state.stop_checkup();
    Json(view(&state))
}

/// Why a checkup cannot go on, in words for a person.
type Ended = String;

struct Job {
    state: AppState,
    session: String,
    stop: Arc<AtomicBool>,
}

/// The first module of the bus every car has, which is the engine's.
fn main_module(s: &DiagnosticService) -> Option<String> {
    let modules = s.store().modules(s.session_id()).ok()?;
    modules.into_iter().map(|m| m.module_key).find(|k| k.starts_with("ECU_"))
}

/// When the car was last searched for computers, and whether its second bus
/// had any, given the scan just done and the checkup before it.
fn searched_by(scan: &ToolResult, previous: Option<&Kept>) -> (Option<String>, bool) {
    let data = scan.data.as_ref();
    if data.is_none_or(|d| d["searched"] != json!(false)) {
        let warned = scan.warnings.iter().any(|w| w.code == "second_bus_silent");
        return (Some(aim_types::now().to_rfc3339()), warned);
    }
    // Only the known ones were asked, so the older search still stands.
    previous.map_or((None, false), |p| (Some(p.searched_at().into()), p.nothing_on_second_bus))
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What an engine check that did not work means for a person.
fn plain_reason(result: &ToolResult) -> String {
    match result.error.as_ref().map(|e| e.code) {
        Some(ErrorCode::VehicleNotResponding | ErrorCode::NoData) => {
            String::from("The car did not answer.")
        }
        _ => result.error.as_ref().map(|e| e.message.clone()).unwrap_or_default(),
    }
}

impl Job {
    /// Change the run, if it is still this one.
    fn update(&self, change: impl FnOnce(&mut Run)) {
        if let Ok(mut slot) = self.state.checkup.lock() {
            if let Some(run) = slot.as_mut().filter(|r| Arc::ptr_eq(&r.stop, &self.stop)) {
                change(run);
            }
        }
    }

    fn step(&self, id: &str, state: StepState, detail: Option<String>) {
        self.update(|run| {
            if let Some(step) = run.steps.iter_mut().find(|s| s.id == id) {
                step.state = state;
                step.detail = detail;
            }
        });
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn finish(&self, problem: Option<Ended>) {
        let stopped = self.stopped();
        self.update(|run| {
            run.running = false;
            run.problem = problem;
            for step in &mut run.steps {
                if matches!(step.state, StepState::Waiting | StepState::Running) {
                    step.state = StepState::Skipped;
                    if stopped {
                        step.detail = Some(String::from("Stopped"));
                    }
                }
            }
        });
    }

    /// Ask the car something, in the session this checkup began in.
    async fn ask<T: Send + 'static>(
        &self,
        what: &'static str,
        f: impl FnOnce(&mut DiagnosticService) -> T + Send + 'static,
    ) -> Result<T, Ended> {
        let session = self.session.clone();
        let gone = || String::from("The adapter was disconnected.");
        self.state
            .with_service_named(what, move |s| {
                (s.session_id().to_string() == session).then(|| f(s))
            })
            .await
            .map_err(|_| gone())?
            .ok_or_else(gone)
    }

    /// The same for a read of the car. A lost adapter ends the checkup; any
    /// other failure is the step's own.
    async fn read(
        &self,
        what: &'static str,
        f: impl FnOnce(&mut DiagnosticService) -> ToolResult + Send + 'static,
    ) -> Result<ToolResult, Ended> {
        let result = self.ask(what, f).await?;
        match result.error.as_ref().map(|e| e.code) {
            Some(ErrorCode::TransportDisconnected | ErrorCode::NoActiveSession) => {
                Err(String::from("The adapter was disconnected."))
            }
            _ => Ok(result),
        }
    }

    async fn run(&self, everything: bool) -> Result<(), Ended> {
        // ---- which car
        self.step("identify", StepState::Running, None);
        let identify = self.read("reading the VIN", |s| s.identify_vehicle(BY)).await?;
        let vin = identify.data.as_ref().and_then(|d| d["vin"].as_str()).map(String::from);
        let name = self.ask("reading the VIN", |s| s.vehicle_name()).await?;
        let previous = vin.as_deref().and_then(|v| self.kept(v));
        self.step(
            "identify",
            if identify.success { StepState::Done } else { StepState::Failed },
            if identify.success { None } else { Some(plain_reason(&identify)) },
        );
        self.update(|run| {
            run.identify = Some(identify);
            run.name = name;
            run.last_full = previous.as_ref().map(|p| p.summary.taken_at.clone());
        });
        if self.stopped() {
            return Ok(());
        }

        // ---- what is known about cars like it
        self.look_up(vin.is_some()).await?;
        if self.stopped() {
            return Ok(());
        }

        // ---- the bus every car has, with the engine on it
        self.step("codes", StepState::Running, None);
        let modules = self.read("finding the main computers", |s| s.scan_primary_modules(BY));
        let modules = modules.await?;
        if !modules.success {
            // Nobody at home on the one bus every car has. There is nothing to
            // go on with, and saying so is the result.
            let why = plain_reason(&modules);
            self.step("codes", StepState::Failed, Some(why.clone()));
            return Err(why);
        }
        let codes = self.read("reading the main computers", |s| s.read_dtcs(None, BY)).await?;
        let readiness = self.read("reading the engine light", |s| s.read_readiness(BY)).await?;
        // Running, or only switched on? Half of what is read means something
        // different in the two, and nothing else in the record says which.
        self.ask("checking whether the engine runs", |s| {
            if let Some(key) = main_module(s) {
                s.read_pid(&key, "engine_rpm", BY);
            }
        })
        .await?;
        let quick = self.summarise(None, &codes, &readiness, previous.as_ref()).await?;
        let found = codes.data.as_ref().and_then(|d| d["dtcs"].as_array()).map_or(0, |list| {
            list.iter().filter_map(|d| d["code"].as_str()).collect::<BTreeSet<_>>().len()
        });
        self.step(
            "codes",
            if codes.success { StepState::Done } else { StepState::Failed },
            Some(if !codes.success {
                plain_reason(&codes)
            } else if found == 0 {
                String::from("None stored")
            } else {
                count(found, "code", "codes")
            }),
        );
        self.update(|run| run.summary = Some(quick));
        if self.stopped() {
            return Ok(());
        }

        // ---- every computer
        let not_now = if everything { None } else { self.why_not_now(previous.as_ref()).await? };
        let mut complete = false;
        let mut searched = (None, false);
        if let Some(why) = not_now {
            self.step("computers", StepState::Skipped, Some(why));
        } else {
            self.step("computers", StepState::Running, None);
            let recent = previous.as_ref().filter(|p| {
                !everything
                    && aim_types::days_since(p.searched_at())
                        .is_some_and(|d| (0..SEARCH_LASTS_DAYS).contains(&d))
            });
            let last =
                recent.map(|p| (p.summary.computers + p.summary.silent, p.nothing_on_second_bus));
            let scan = match last {
                Some((expected, nothing_on_second_bus)) => {
                    let known = move |s: &mut DiagnosticService| {
                        s.scan_known_modules(expected, nothing_on_second_bus, BY)
                    };
                    self.read("checking every computer", known).await?
                }
                None => self.read("checking every computer", |s| s.scan_all_modules(BY)).await?,
            };
            let summary =
                self.summarise(Some(scan.clone()), &codes, &readiness, previous.as_ref()).await?;
            complete = scan.success && summary.complete;
            let answered = scan.data.as_ref().and_then(|d| d["module_count"].as_u64());
            self.step(
                "computers",
                if complete { StepState::Done } else { StepState::Failed },
                Some(match answered {
                    Some(n) if complete => match scan.data.as_ref().map(|d| &d["quiet"]) {
                        Some(Value::Array(quiet)) if !quiet.is_empty() => {
                            format!("{n} answered, {} did not this time", quiet.len())
                        }
                        _ => format!("{n} answered"),
                    },
                    Some(n) => format!("Stopped after {n}"),
                    None if self.stopped() => String::from("Stopped"),
                    None => plain_reason(&scan),
                }),
            );
            if scan.success {
                self.update(|run| run.summary = Some(summary));
            }
            if complete {
                searched = searched_by(&scan, previous.as_ref());
            }
        }
        if self.stopped() {
            return Ok(());
        }

        // ---- what else this car will say
        let wanted: Option<BTreeSet<String>> = (!complete).then(|| {
            // Without the whole car on record, only what answered last time.
            previous
                .iter()
                .flat_map(|p| &p.extras)
                .filter_map(|e| e["signal_id"].as_str().map(String::from))
                .collect()
        });
        if wanted.as_ref().is_some_and(BTreeSet::is_empty) {
            self.step("extras", StepState::Skipped, None);
        } else {
            self.step("extras", StepState::Running, None);
            let extras = self.read("trying extra readings", move |s| s.read_extras(wanted, BY));
            let extras = extras.await?;
            let list = extras
                .data
                .as_ref()
                .and_then(|d| d["readings"].as_array().cloned())
                .unwrap_or_default();
            self.step(
                "extras",
                StepState::Done,
                Some(if list.is_empty() {
                    String::from("None answered")
                } else {
                    count(list.len(), "answered", "answered")
                }),
            );
            self.update(|run| run.extras = list);
        }

        if complete {
            self.keep(vin.as_deref(), searched);
        }
        Ok(())
    }

    async fn look_up(&self, have_vin: bool) -> Result<(), Ended> {
        if !have_vin {
            self.step("lookup", StepState::Skipped, Some(String::from("Needs the VIN")));
            return Ok(());
        }
        if !lookup::allowed(&self.state) {
            self.step("lookup", StepState::Skipped, Some(String::from("Off in Settings")));
            // What is already here is still used.
            if let Some(name) = self.ask("reading the VIN", |s| s.vehicle_name()).await? {
                let kept = lookup::kept_recalls(&self.state, &name);
                self.update(|run| run.recalls = kept);
            }
            return Ok(());
        }
        self.step("lookup", StepState::Running, None);
        let found = lookup::look_up(&self.state).await;
        let name = self.ask("reading the VIN", |s| s.vehicle_name()).await?;
        let mut got = Vec::new();
        if found.commands > 0 {
            got.push(count(found.commands, "extra reading to try", "extra readings to try"));
        }
        if let Some(list) = found.recalls.as_ref().filter(|l| !l.recalls.is_empty()) {
            got.push(count(list.recalls.len(), "recall for this model", "recalls for this model"));
        }
        // Something may have come of it even with one service out of reach.
        let known = name.as_ref().is_some_and(|n| n.looked_up);
        let state = if known { StepState::Done } else { StepState::Failed };
        let detail = match (&found.problem, got.is_empty()) {
            (Some(_), true) => {
                Some(String::from("Could not get online. Everything else still works."))
            }
            (Some(_), false) => {
                Some(format!("{}. Some of it could not be reached.", got.join(", ")))
            }
            (None, true) => None,
            (None, false) => Some(got.join(", ")),
        };
        self.step("lookup", state, detail);
        self.update(|run| {
            run.name = name;
            run.recalls = found.recalls;
        });
        Ok(())
    }

    /// Why every computer should not be asked right now, when nobody asked for
    /// it.
    async fn why_not_now(&self, previous: Option<&Kept>) -> Result<Option<String>, Ended> {
        let days = previous.and_then(|p| aim_types::days_since(&p.summary.taken_at));
        if let Some(days) = days.filter(|d| (0..FULL_CHECKUP_LASTS_DAYS).contains(d)) {
            return Ok(Some(match days {
                0 => String::from("Done within the last day"),
                1 => String::from("Done a day ago"),
                n => format!("Done {n} days ago"),
            }));
        }
        let speed = self
            .ask("checking that the car is standing still", |s| {
                let key = main_module(s)?;
                let read = s.read_pid(&key, "vehicle_speed", BY);
                read.values.iter().find(|v| v.signal_id == "vehicle_speed")?.value.as_f64()
            })
            .await?;
        // A car that does not say how fast it is going is taken to be parked:
        // that is where somebody plugs in for the first time.
        Ok(speed
            .filter(|s| *s > 0.0)
            .map(|_| String::from("Not while driving. Park and press the button to check them.")))
    }

    async fn summarise(
        &self,
        scan: Option<ToolResult>,
        codes: &ToolResult,
        readiness: &ToolResult,
        previous: Option<&Kept>,
    ) -> Result<Summary, Ended> {
        let (codes, readiness) = (codes.clone(), readiness.clone());
        let previous = previous.map(|p| p.summary.clone());
        self.ask("working out the result", move |s| {
            let names = s
                .store()
                .modules(s.session_id())
                .unwrap_or_default()
                .into_iter()
                .map(|m| (m.module_key, (m.name, m.address)))
                .collect();
            let reads = Reads {
                full_scan: scan.as_ref(),
                codes: Some(&codes),
                readiness: Some(&readiness),
                names,
            };
            summarise(&reads, previous.as_ref(), &s.decoders().next_steps)
        })
        .await
    }

    fn kept(&self, vin: &str) -> Option<Kept> {
        let (_, body) = self.state.store.checkup(vin).ok().flatten()?;
        serde_json::from_str(&body).ok()
    }

    fn keep(&self, vin: Option<&str>, searched: (Option<String>, bool)) {
        let Some(vin) = vin else { return };
        let Ok(slot) = self.state.checkup.lock() else { return };
        let Some(run) = slot.as_ref().filter(|r| Arc::ptr_eq(&r.stop, &self.stop)) else { return };
        let Some(summary) = run.summary.clone() else { return };
        let taken_at = summary.taken_at.clone();
        let (searched_at, nothing_on_second_bus) = searched;
        let extras = run.extras.clone();
        let kept = Kept { summary, extras, searched_at, nothing_on_second_bus };
        // Losing the copy loses the comparison next time, not this result.
        if let Ok(body) = serde_json::to_string(&kept) {
            if let Err(e) = self.state.store.store_checkup(vin, &taken_at, &body) {
                tracing::warn!(error = %e, "the checkup could not be kept");
            }
        }
    }
}
