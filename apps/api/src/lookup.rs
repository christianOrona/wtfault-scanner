//! Asking outside services what is known about a kind of car.
//!
//! Three questions, and none of them says which car is connected:
//!
//! | Asked | Sent | For |
//! |---|---|---|
//! | NHTSA's VIN decoder | the VIN without its six-digit serial number | make, model, engine |
//! | OBDb, on GitHub | a make and model | what else the car can be asked |
//! | NHTSA's recall service | a make, model and year | recalls of cars like it |
//!
//! Every answer is kept, so each is asked for once in a while and is there
//! without a network. A checkup asks by itself unless that is turned off in
//! Settings; the buttons on the vehicle card ask whatever the setting says,
//! because pressing one is asking.

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use aim_decoders::recalls::{self, Recall};
use aim_types::{AimError, ErrorCode};
use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

/// How old a kept OBDb set may be before it is asked for again. OBDb changes
/// weekly: `Ford-F-250` was empty in September 2026 and held 306 commands in
/// December, and a kept answer used to be the last one ever asked for.
const SIGNALS_FRESH: Duration = Duration::from_secs(30 * 24 * 3600);
/// How old a kept recall list may be.
const RECALLS_FRESH_DAYS: i64 = 7;
/// The largest reply read from anything but OBDb.
const MAX_REPLY: usize = 2 * 1024 * 1024;

/// Fetch one address. The status is the caller's to judge: these services use
/// 400 and 404 to say "nothing under that name".
async fn fetch(state: &AppState, url: &str, who: &str, max: usize) -> ApiResult<(u16, String)> {
    // A test points this at a server of its own. Nothing else sets it.
    let url = match &state.config.online_base {
        Some(base) => format!("{base}/{}", url.trim_start_matches("https://")),
        None => url.to_string(),
    };
    let client = reqwest::Client::builder()
        // Short, because somebody is standing at a car waiting for this, and
        // a garage often has no signal at all.
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| ApiError::bad_request(format!("could not build an http client: {e}")))?;
    let response = client.get(&url).send().await.map_err(|e| {
        ApiError::bad_request(format!(
            "could not reach {who}: {}. Nothing was changed.",
            // Without the address, which holds part of a VIN.
            e.without_url()
        ))
    })?;
    let status = response.status().as_u16();
    // Checked against the declared length first where there is one, and again
    // after reading, because a declared length is a claim by the server.
    let too_large = || ApiError::bad_request(format!("the reply from {who} is too large"));
    if response.content_length().is_some_and(|n| n as usize > max) {
        return Err(too_large());
    }
    let text = response.text().await.map_err(|e| {
        ApiError::bad_request(format!("could not read the reply from {who}: {}", e.without_url()))
    })?;
    if text.len() > max {
        return Err(too_large());
    }
    Ok((status, text))
}

fn refused(who: &str, status: u16) -> ApiError {
    ApiError::bad_request(format!("{who} answered {status}. Nothing was changed."))
}

/// Ask for a fresh answer even when one is kept.
#[derive(Debug, Default, Deserialize)]
pub struct Refresh {
    /// Ask again.
    #[serde(default)]
    refresh: bool,
}

// -------------------------------------------------------------- what it is

const VPIC: &str = "NHTSA vPIC";

/// `GET /api/v1/vehicles/vpic`: the kept NHTSA answer, if any. Never touches
/// the network.
pub async fn vpic_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let cached = state.with_service(|s| s.cached_vpic()).await?;
    Ok(Json(json!({ "cached": cached.as_ref().map(cached_json) })))
}

/// `POST /api/v1/vehicles/vpic`: what kind of car the VIN names.
pub async fn lookup_vpic(
    State(state): State<AppState>,
    Json(body): Json<Refresh>,
) -> ApiResult<Json<Value>> {
    let from_cache = !ask_vpic(&state, body.refresh).await?;
    let mut held = state
        .with_service(|s| s.cached_vpic())
        .await?
        .as_ref()
        .map(cached_json)
        .ok_or_else(|| ApiError::internal("the NHTSA reply was not kept"))?;
    held["from_cache"] = json!(from_cache);
    Ok(Json(held))
}

/// Make sure an answer is kept. Returns whether one had to be fetched.
async fn ask_vpic(state: &AppState, refresh: bool) -> ApiResult<bool> {
    let (cached, request) = state.with_service(|s| (s.cached_vpic(), s.vpic_request())).await?;
    let url = request?;
    if cached.is_some() && !refresh {
        return Ok(false);
    }
    let (status, text) = fetch(state, &url, VPIC, MAX_REPLY).await?;
    if !(200..300).contains(&status) {
        return Err(refused(VPIC, status));
    }
    state.with_service(move |s| s.record_vpic_reply(&text, &url)).await??;
    Ok(true)
}

fn cached_json(reply: &aim_session::StoredVpicReply) -> Value {
    json!({
        "vin": reply.vin,
        "fetched_at": reply.fetched_at,
        "source_url": reply.source_url,
        "decode": aim_decoders::parse_decode_vin_values(&reply.body).ok()
    })
}

// ------------------------------------------------------- what it can be asked

const OBDB: &str = "OBDb";

/// The OBDb repository for the connected car, or why there is none.
async fn obdb_repository(state: &AppState) -> ApiResult<Result<String, String>> {
    let Some(reply) = state.with_service(|s| s.cached_vpic()).await? else {
        return Ok(Err(String::from(
            "look the vehicle up with NHTSA first: OBDb is organised by make and model",
        )));
    };
    let Ok(decode) = aim_decoders::parse_decode_vin_values(&reply.body) else {
        return Ok(Err(String::from(
            "the kept NHTSA reply for this VIN no longer reads; look the vehicle up again",
        )));
    };
    Ok(aim_decoders::obdb::repository_name(
        decode.make.as_deref().unwrap_or(""),
        decode.model.as_deref().unwrap_or(""),
    )
    .ok_or_else(|| {
        String::from(
            "NHTSA did not give a make and model for this VIN, so there is no OBDb signal set \
             to look for",
        )
    }))
}

/// The model's own set first, then the make's. OBDb keeps a make-level set
/// (`Ford`) beside the model ones, and a model's set is sometimes empty.
fn in_order(repository: &str) -> Vec<String> {
    std::iter::once(repository.to_string())
        .chain(aim_decoders::obdb::make_repository(repository))
        .collect()
}

fn kept_set(state: &AppState, repository: &str) -> Option<(String, PathBuf)> {
    let dir = state.config.profiles_dir.as_deref()?;
    in_order(repository)
        .into_iter()
        .find_map(|r| aim_decoders::obdb::cached_signalset(dir, &r).map(|p| (r, p)))
}

/// `GET /api/v1/vehicles/obdb`: which set belongs to the connected car, and
/// whether it is kept. Never touches the network.
pub async fn obdb_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let repo = match obdb_repository(&state).await? {
        Err(why) => return Ok(Json(json!({ "repository": null, "why_not": why }))),
        Ok(repo) => repo,
    };
    let kept = kept_set(&state, &repo).map(|(r, _)| r);
    Ok(Json(json!({
        "repository": repo,
        "kept": kept.is_some(),
        "kept_repository": kept,
        "source": aim_decoders::obdb::repository_url(&repo),
    })))
}

/// `POST /api/v1/vehicles/obdb`: fetch the connected car's signal set, keep it
/// and use it at once.
pub async fn fetch_obdb(
    State(state): State<AppState>,
    Json(body): Json<Refresh>,
) -> ApiResult<Json<Value>> {
    Ok(Json(ask_obdb(&state, body.refresh).await?))
}

async fn ask_obdb(state: &AppState, refresh: bool) -> ApiResult<Value> {
    let repo = obdb_repository(state)
        .await?
        .map_err(|why| ApiError::from(AimError::new(ErrorCode::PreconditionFailed, why)))?;
    let Some(dir) = state.config.profiles_dir.clone() else {
        return Err(ApiError::bad_request(
            "this build has no profiles directory, so there is nowhere to keep a signal set",
        ));
    };

    let answer = |from_cache: bool, kept: &str, path: &std::path::Path, commands: Option<usize>| {
        json!({
            "from_cache": from_cache,
            "commands": commands,
            "repository": kept,
            "make_level": kept != repo,
            "path": path.display().to_string(),
            "source": aim_decoders::obdb::repository_url(kept),
        })
    };

    let kept = kept_set(state, &repo);
    if let (false, Some((name, path))) = (refresh, &kept) {
        let fresh = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_none_or(|age| age < SIGNALS_FRESH);
        if fresh {
            use_kept_sets(state).await?;
            return Ok(answer(true, name, path, None));
        }
    }

    let mut found = None;
    for candidate in in_order(&repo) {
        match download_signalset(state, &candidate).await {
            Ok(Some((text, commands))) => {
                found = Some((candidate, text, commands));
                break;
            }
            Ok(None) => {}
            // An old copy is better than none when the network is not there.
            Err(e) => {
                let Some((name, path)) = &kept else { return Err(e) };
                use_kept_sets(state).await?;
                return Ok(answer(true, name, path, None));
            }
        }
    }
    // OBDb has a repository for many models whose signal set is still empty.
    // Keeping that would look like a vehicle with nothing to offer, so it is
    // said plainly instead and nothing is kept.
    let Some((name, text, commands)) = found else {
        return Err(ApiError::from(AimError::not_found(format!(
            "OBDb has no signals recorded for {} yet. Nothing was changed.",
            in_order(&repo).join(" or ")
        ))));
    };

    // Refuses anything that is not a signal set, before writing.
    let path = aim_decoders::obdb::cache_signalset(&dir, &name, &text)?;
    use_kept_sets(state).await?;

    // The result is dropped: a set that was kept must never be reported as a
    // failure because the note about it did not land. This is what puts the
    // gain on the scorecard (#56).
    let (subject, claim) = aim_decoders::obdb::signalset_finding(&name, commands);
    let source = aim_decoders::obdb::repository_url(&name);
    let _ = state
        .with_service(move |s| {
            s.record_finding(
                &subject,
                aim_session::FindingOutcome::Observed,
                &claim,
                &source,
                "fetched_from_obdb",
            )
        })
        .await;
    Ok(answer(false, &name, &path, Some(commands)))
}

/// Read the kept sets again and give them to the car that is connected.
///
/// They used to wait for the next start of the app, by which time the car they
/// were fetched for was usually gone.
async fn use_kept_sets(state: &AppState) -> ApiResult<()> {
    state.reload_profiles()?;
    let catalog = state.decoders().catalog.clone();
    state.with_service(move |s| s.use_catalog(catalog)).await
}

/// One OBDb signal set and how many commands it holds, or `None` when OBDb has
/// no set for that repository or the set is empty.
async fn download_signalset(state: &AppState, repo: &str) -> ApiResult<Option<(String, usize)>> {
    let url = aim_decoders::obdb::signalset_url(repo);
    let (status, text) = fetch(state, &url, OBDB, aim_decoders::obdb::MAX_SIGNALSET_BYTES).await?;
    match status {
        404 => return Ok(None),
        200..=299 => {}
        other => return Err(refused(OBDB, other)),
    }
    // Anything that does not parse is passed on, so the keeping step can
    // refuse it with its own error rather than it passing for an empty set.
    match aim_decoders::signalset::SignalSet::from_json(&text).map(|s| s.commands.len()) {
        Ok(0) => Ok(None),
        Ok(n) => Ok(Some((text, n))),
        Err(_) => Ok(Some((text, 0))),
    }
}

// ------------------------------------------------------------------ recalls

const RECALLS: &str = "NHTSA's recall service";

/// The recalls of cars like this one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallList {
    /// The names asked for that NHTSA files something under. Empty means it
    /// knows no such name, which is not the same as no recalls.
    pub filed_under: Vec<String>,
    /// The campaigns, the most urgent first.
    pub recalls: Vec<Recall>,
    /// When NHTSA was asked.
    #[serde(default)]
    pub fetched_at: String,
}

/// `GET /api/v1/vehicles/recalls`: the kept list for the connected car, or
/// null. Never touches the network.
pub async fn recall_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let name = state.with_service(|s| s.vehicle_name()).await?;
    Ok(Json(json!({ "recalls": name.and_then(|n| kept_recalls(&state, &n)) })))
}

/// What a kept list is filed under here. A kind of car, never a VIN.
fn subject(name: &aim_diagnostics::VehicleName) -> Option<String> {
    let (make, model, year) = (name.make.as_deref()?, name.model.as_deref()?, name.year?);
    Some(format!("recalls/{make}/{model}/{year}").to_lowercase())
}

/// The kept recall list for a car, when there is one.
pub fn kept_recalls(state: &AppState, name: &aim_diagnostics::VehicleName) -> Option<RecallList> {
    let (fetched_at, body) = state.store.online_reply(&subject(name)?).ok().flatten()?;
    let list: RecallList = serde_json::from_str(&body).ok()?;
    Some(RecallList { fetched_at, ..list })
}

async fn ask_recalls(
    state: &AppState,
    name: &aim_diagnostics::VehicleName,
) -> ApiResult<Option<RecallList>> {
    let (Some(subject), Some(make), Some(model), Some(year)) =
        (subject(name), &name.make, &name.model, name.year)
    else {
        return Ok(None);
    };
    if let Some(kept) = kept_recalls(state, name) {
        let fresh = aim_types::days_since(&kept.fetched_at).is_some_and(|d| d < RECALLS_FRESH_DAYS);
        if fresh {
            return Ok(Some(kept));
        }
    }
    let mut lists = Vec::new();
    let mut filed_under = Vec::new();
    let mut source = String::new();
    for model in recalls::names_to_ask(make, model) {
        let url = recalls::recalls_url(make, &model, year)?;
        let (status, text) = fetch(state, &url, RECALLS, MAX_REPLY).await?;
        match status {
            200..=299 => {
                lists.push(recalls::parse_recalls(&text)?);
                filed_under.push(model);
            }
            // How it says it has nothing under that name.
            400 | 404 => {}
            other => return Err(refused(RECALLS, other)),
        }
        source = url;
    }
    let list =
        RecallList { filed_under, recalls: recalls::merge(lists), fetched_at: String::new() };
    let body = serde_json::to_string(&list).map_err(|e| ApiError::internal(e.to_string()))?;
    state.store.store_online_reply(&subject, &source, &body)?;
    Ok(kept_recalls(state, name))
}

// ---------------------------------------------------------------- all of it

/// What a look-up brought.
#[derive(Debug, Default)]
pub struct Found {
    /// Community commands now known for this car.
    pub commands: usize,
    /// The recall list.
    pub recalls: Option<RecallList>,
    /// The first thing that went wrong, when something did.
    pub problem: Option<String>,
}

/// Ask all three, each on its own: one that fails does not lose the others.
pub async fn look_up(state: &AppState) -> Found {
    let mut found = Found::default();
    let mut trouble = |e: ApiError| {
        tracing::info!(error = %e.message(), "a look-up did not work");
        found.problem.get_or_insert_with(|| e.message().to_string());
    };
    if let Err(e) = ask_vpic(state, false).await {
        trouble(e);
        // Without a make and model there is nothing to ask the others.
        return found;
    }
    if let Err(e) = ask_obdb(state, false).await {
        // No set for this model is an answer, not a problem.
        if e.code() != ErrorCode::NotFound {
            trouble(e);
        }
    }
    let name = state.with_service(|s| s.vehicle_name()).await.ok().flatten();
    if let Some(name) = name {
        match ask_recalls(state, &name).await {
            Ok(list) => found.recalls = list,
            Err(e) => {
                trouble(e);
                found.recalls = kept_recalls(state, &name);
            }
        }
    }
    found.commands = state
        .with_service(|s| {
            use aim_decoders::KnowledgeProvider;
            s.decoders().catalog.signals(&s.knowledge_context()).len()
        })
        .await
        .unwrap_or(0);
    found
}

// ------------------------------------------------------------------ setting

/// The body of `POST /api/v1/settings/online`.
#[derive(Debug, Deserialize)]
pub struct OnlineBody {
    /// Whether a checkup may look the car up by itself.
    lookup: bool,
}

/// Whether a checkup may look a car up by itself.
pub fn allowed(state: &AppState) -> bool {
    // A settings file that cannot be read says nothing about what somebody
    // chose, so nothing is sent.
    state.settings.load().map(|s| !s.lookups_off).unwrap_or(false)
}

/// `GET /api/v1/settings/online`
pub async fn online_setting(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "lookup": allowed(&state) }))
}

/// `POST /api/v1/settings/online`
pub async fn set_online_setting(
    State(state): State<AppState>,
    Json(body): Json<OnlineBody>,
) -> ApiResult<Json<Value>> {
    let failed = |e: aim_agent::AgentError| ApiError::internal(e.to_string());
    let mut settings = state.settings.load().map_err(failed)?;
    settings.lookups_off = !body.lookup;
    state.settings.save(&settings).map_err(failed)?;
    Ok(Json(json!({ "lookup": body.lookup })))
}
