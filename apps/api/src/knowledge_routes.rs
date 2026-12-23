//! What is known about each car, what does not agree, and who decided.
//!
//! The ledger is [`aim_session::ledger`]'s and the model's part is
//! [`aim_agent::reconcile`]'s. This puts one in front of the other, and both
//! in front of the person.

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use aim_agent::reconcile::{self, AskedFact, Fit, Question, MAX_FACTS, MAX_QUESTIONS};
use aim_session::ledger::{NewDecision, PERSON};
use aim_session::{Action, Standing, SubjectView};
use aim_types::{AimError, Timestamp};
use axum::extract::{Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The note on a contradiction that says which fact the model would pick. Not
/// a fact id, which is what the other notes are filed under.
const SUGGESTS: &str = "suggests";

/// The most requests one look makes. Free models allow few a day.
const MAX_REQUESTS: usize = 3;

/// Which car.
#[derive(Debug, Deserialize)]
pub struct LedgerQuery {
    /// Its VIN. Absent for the connected one.
    #[serde(default)]
    vin: Option<String>,
}

/// `GET /api/v1/knowledge`: everything known about one car by subject, with
/// what is kept behind each and why.
pub async fn ledger(
    State(state): State<AppState>,
    Query(q): Query<LedgerQuery>,
) -> ApiResult<Json<Value>> {
    let vin = match q.vin.map(|v| v.trim().to_ascii_uppercase()).filter(|v| !v.is_empty()) {
        Some(vin) => vin,
        None => state
            .with_service(|s| s.identity().settled("vin").map(String::from))
            .await?
            .ok_or_else(|| AimError::not_found("this car has not given a VIN"))?,
    };
    let subjects = state.store.ledger(&vin)?;
    Ok(Json(json!({ "vin": vin, "subjects": subjects })))
}

/// Each car's name, by VIN.
fn names(state: &AppState) -> BTreeMap<String, String> {
    let garage = state.store.garage().unwrap_or_default();
    garage
        .into_iter()
        .filter_map(|e| {
            // The same words the Garage uses for it.
            let v = aim_diagnostics::VehicleName::new(&e.vehicle, None);
            let described = [v.year.map(|y| y.to_string()), v.make.clone(), v.model.clone()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            let name = e.nickname.clone().unwrap_or(described);
            e.vehicle.vin.clone().map(|vin| (vin, name))
        })
        .collect()
}

/// `GET /api/v1/knowledge/questions`: what only the person can settle, over
/// every car, and how much more is still side by side.
pub async fn questions(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let names = names(&state);
    let (mut asking, mut open) = (Vec::new(), 0);
    for (vin, _) in state.store.vehicles_with_knowledge()? {
        for view in state.store.ledger(&vin)? {
            match view.standing {
                Standing::Asking => {
                    let decision = view.decision.as_ref();
                    asking.push(json!({
                        "vin": vin,
                        "car": names.get(&vin).filter(|n| !n.is_empty()),
                        "suggests": decision.and_then(|d| d.notes.get(SUGGESTS)),
                        "reason": decision.map(|d| &d.reason),
                        "asked_by": decision.map(|d| &d.decided_by),
                        "subject": view,
                    }));
                }
                Standing::Open => open += 1,
                Standing::Settled | Standing::Unsure => {}
            }
        }
    }
    Ok(Json(json!({ "questions": asking, "open": open })))
}

/// What a person decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// This one is right.
    Keep,
    /// They are all right.
    Both,
    /// Nobody can say. Leave them side by side and stop asking.
    Leave,
    /// Take this one out of view.
    Hide,
}

/// Body of `POST /api/v1/knowledge/decide`.
#[derive(Debug, Deserialize)]
pub struct DecideBody {
    /// The car.
    vin: String,
    /// What the facts are about.
    subject: String,
    /// What to do.
    choice: Choice,
    /// The fact to keep or hide.
    #[serde(default)]
    fact: Option<String>,
    /// When each holds, by fact id, for facts that are all right.
    #[serde(default)]
    conditions: BTreeMap<String, String>,
}

fn one_subject(state: &AppState, vin: &str, subject: &str) -> ApiResult<SubjectView> {
    state
        .store
        .ledger(vin)?
        .into_iter()
        .find(|v| v.subject == subject)
        .ok_or_else(|| AimError::not_found(format!("nothing is known about {subject}")).into())
}

/// `POST /api/v1/knowledge/decide`
///
/// About what is shown. It never makes anything a measurement, and whether a
/// module may be written to does not depend on it.
pub async fn decide(
    State(state): State<AppState>,
    Json(body): Json<DecideBody>,
) -> ApiResult<Json<Value>> {
    let view = one_subject(&state, &body.vin, &body.subject)?;
    let mut shown: Vec<String> = view.shown.iter().map(|s| s.fact.id.clone()).collect();
    let chosen = || -> Result<String, ApiError> {
        body.fact.clone().ok_or_else(|| AimError::bad_request("say which fact it is about").into())
    };
    let (action, facts, reason) = match body.choice {
        Choice::Keep => {
            let first = chosen()?;
            // One kept behind can be chosen too: that is how a person says the
            // app is showing the wrong one.
            shown.retain(|id| *id != first);
            shown.insert(0, first);
            (Action::Keep, shown, "You chose the other one.")
        }
        Choice::Both => (Action::Both, shown, "You said they are all true."),
        Choice::Leave => (Action::Unsure, shown, "You left it undecided."),
        Choice::Hide => (Action::Hide, vec![chosen()?], "You removed it."),
    };
    let notes = match body.choice {
        Choice::Both => body
            .conditions
            .iter()
            .filter(|(id, _)| facts.contains(id))
            .map(|(id, c)| (id.clone(), c.trim().chars().take(300).collect()))
            .collect(),
        _ => BTreeMap::new(),
    };
    let id = state.store.decide(
        &body.vin,
        &NewDecision {
            subject: body.subject.clone(),
            action,
            facts,
            notes,
            reason: reason.into(),
            decided_by: PERSON.into(),
        },
    )?;
    state.sync.wake();
    let subject = one_subject(&state, &body.vin, &body.subject)?;
    Ok(Json(json!({ "decision": id, "subject": subject })))
}

/// Body of `POST /api/v1/knowledge/undo`.
#[derive(Debug, Deserialize)]
pub struct UndoBody {
    /// The decision to take back.
    decision: String,
}

/// `POST /api/v1/knowledge/undo`
pub async fn undo(
    State(state): State<AppState>,
    Json(body): Json<UndoBody>,
) -> ApiResult<Json<Value>> {
    let id = state.store.undo_decision(&body.decision, "You undid it.")?;
    state.sync.wake();
    Ok(Json(json!({ "undo": id })))
}

/// What a look at facts that do not agree came to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Reconciling {
    /// Settled by the model.
    pub settled: usize,
    /// Put to the person.
    pub asking: usize,
    /// Still side by side.
    pub open: usize,
    /// Why nothing more was settled, when something is in the way.
    pub problem: Option<String>,
}

/// `POST /api/v1/knowledge/reconcile`: have the model look now.
pub async fn reconcile_now(State(state): State<AppState>) -> ApiResult<Json<Reconciling>> {
    let done = reconcile(&state, true).await;
    if done.settled + done.asking > 0 {
        state.sync.wake();
    }
    Ok(Json(done))
}

/// Everything that is still open, as the model is asked it.
fn open_questions(state: &AppState) -> Vec<(String, SubjectView, Question)> {
    let vins = state.store.known_vins().unwrap_or_default();
    // Always, whatever the setting for prompts says: how two facts fit
    // together never depends on which car it is.
    let without_vin = |s: &str| crate::support::withhold_identifiers(s, &vins).0;
    let mut out = Vec::new();
    for (vin, _) in state.store.vehicles_with_knowledge().unwrap_or_default() {
        for view in state.store.ledger(&vin).unwrap_or_default() {
            if view.standing != Standing::Open || view.shown.len() > MAX_FACTS {
                continue;
            }
            let facts = view
                .shown
                .iter()
                .map(|s| {
                    let f = &s.fact;
                    AskedFact {
                        id: f.id.clone(),
                        outcome: f.finding.outcome.as_str().into(),
                        claim: without_vin(&f.finding.claim),
                        evidence: without_vin(&f.finding.evidence),
                        measured: f.measured,
                        first_seen: f.first_seen_at.clone(),
                        last_seen: f.finding.observed_at.clone(),
                        last_seen_at: Timestamp::parse_rfc3339(&f.finding.observed_at)
                            .map(|t| t.unix_millis())
                            .unwrap_or(0),
                        seen_by: f.sightings.iter().filter_map(|s| s.device.clone()).collect(),
                    }
                })
                .collect();
            let question = Question { about: view.subject.clone(), facts };
            out.push((vin.clone(), view, question));
        }
    }
    out
}

fn key(q: &Question) -> String {
    let mut ids: Vec<&str> = q.facts.iter().map(|f| f.id.as_str()).collect();
    ids.sort_unstable();
    ids.join(",")
}

/// Have the model say how facts that do not agree fit together, and record
/// what it says where that is allowed.
///
/// `asked` is whether a person asked for it. Nobody having asked, what could
/// not be answered before is not asked again.
pub async fn reconcile(state: &AppState, asked: bool) -> Reconciling {
    let mut open = open_questions(state);
    let mut done = Reconciling { open: open.len(), ..Reconciling::default() };
    if !asked {
        let before = state.sync.unanswered.lock().map(|u| u.clone()).unwrap_or_default();
        open.retain(|(_, _, q)| !before.contains(&key(q)));
    }
    if open.is_empty() {
        return done;
    }
    let model = match crate::agent::active_provider(state) {
        Ok(active) => active.provider,
        Err(_) => {
            done.problem = Some("No AI model is set up, so these stay side by side.".into());
            return done;
        }
    };
    for batch in open.chunks(MAX_QUESTIONS).take(MAX_REQUESTS) {
        let asked: Vec<Question> = batch.iter().map(|(_, _, q)| q.clone()).collect();
        let answer = match reconcile::ask(model.as_ref(), &asked).await {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!(error = %e, "the model could not be asked about facts");
                done.problem = Some(format!("The AI model could not be asked: {e}"));
                break;
            }
        };
        for why in &answer.rejected {
            tracing::warn!(why, model = %answer.model, "an answer about facts was not used");
        }
        let mut answered = BTreeSet::new();
        for a in answer.settled {
            let (vin, view, _) = &batch[a.question];
            answered.insert(a.question);
            let mut notes = a.conditions;
            if let Some(id) = a.suggests {
                notes.insert(SUGGESTS.into(), id);
            }
            let new = NewDecision {
                subject: view.subject.clone(),
                action: match a.fit {
                    Fit::Same => Action::Same,
                    Fit::Changed => Action::Changed,
                    Fit::Fuller => Action::Fuller,
                    Fit::Both => Action::Both,
                    Fit::Contradiction => Action::Contradiction,
                    Fit::Unsure => Action::Unsure,
                },
                facts: a.facts,
                notes,
                reason: a.reason,
                decided_by: format!("model:{}", answer.model),
            };
            match state.store.decide(vin, &new) {
                Ok(_) if a.fit == Fit::Contradiction => done.asking += 1,
                Ok(_) => done.settled += 1,
                Err(e) => tracing::warn!(error = %e.message, "a decision was not kept"),
            }
            done.open = done.open.saturating_sub(1);
        }
        if let Ok(mut unanswered) = state.sync.unanswered.lock() {
            for (i, q) in asked.iter().enumerate() {
                match answered.contains(&i) {
                    true => unanswered.remove(&key(q)),
                    false => unanswered.insert(key(q)),
                };
            }
        }
    }
    done
}
