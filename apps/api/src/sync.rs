//! Keeping this device in step with the person's others.
//!
//! The work itself is `aim-sync`'s. This is when it happens, what is
//! remembered between times, and what the screen is told.
//!
//! Nothing here runs until somebody connects a Google account, and it never
//! runs by itself while a car is connected: a sync takes the database for
//! moments at a time, and a scan should not wait for one.

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use aim_agent::settings::{ProviderSettings, SyncSettings};
use aim_agent::{Secret, SettingsStore};
use aim_session::{HandledFile, SessionStore};
use aim_sync::google::{self, Client, Drive, Endpoints};
use aim_sync::{Options, Report, SyncError};
use aim_types::{AimError, ErrorCode};
use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// How long after the app opens the first sync waits. Long enough for a person
/// at a car to have pressed Connect, which then goes first.
const AFTER_OPENING: Duration = Duration::from_secs(12);
/// How often it runs while the app is open.
const EVERY: Duration = Duration::from_secs(15 * 60);
/// What the time of the last good sync is filed under, among the files dealt
/// with. No file in the folder can have this name.
const LAST_GOOD: &str = ".last-good";
/// Where a person takes the app's access away for every device.
const GOOGLE_ACCESS: &str = "https://myaccount.google.com/connections";

/// What the shell knows about the device that the core cannot ask.
pub trait DeviceInfo: Send + Sync {
    /// What the device is called, e.g. "Pixel 9".
    fn name(&self) -> Option<String>;
    /// Whether the connection in use costs by the megabyte.
    fn metered(&self) -> bool;
    /// Open a page in the person's browser. `None` where the core can do that
    /// itself.
    fn open_link(&self, _url: &str) -> Option<Result<(), String>> {
        None
    }
}

/// How the last sync ended.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
enum Ended {
    Done(Report),
    Failed { why: String },
}

/// A sign-in the person has to finish in a browser.
struct Pending {
    code: String,
    url: String,
    expires_at: Instant,
    waiting: tokio::task::AbortHandle,
}

#[derive(Default)]
struct Now {
    running_since: Option<Instant>,
    last: Option<(String, Ended)>,
    pending: Option<Pending>,
    /// Why the last sign-in did not work.
    sign_in_problem: Option<String>,
    /// Google stopped accepting the sign-in there is.
    signed_out: bool,
    /// The model is looking at facts that disagree.
    reconciling: bool,
    /// What the last look came to.
    reconciled: Option<crate::knowledge_routes::Reconciling>,
}

/// Everything a sync keeps between times.
pub struct SyncState {
    now: Mutex<Now>,
    /// Held for the length of a sync, so there is one at a time.
    turn: tokio::sync::Mutex<()>,
    /// Questions about facts that a model could not answer usefully, by the
    /// facts. Not asked again by itself until one changes or the app restarts.
    pub(crate) unanswered: Mutex<std::collections::BTreeSet<String>>,
    wake: tokio::sync::Notify,
    cancel: AtomicBool,
    device: RwLock<Option<Arc<dyn DeviceInfo>>>,
    at: Endpoints,
}

/// A stand-in for Google, on this machine only. Anything else is ignored: it
/// is where the sign-in goes.
fn endpoints() -> Endpoints {
    match std::env::var("AIM_GOOGLE_ENDPOINT") {
        Ok(base) if base.starts_with("http://127.0.0.1:") && !base.contains('@') => {
            let base = base.trim_end_matches('/').to_string();
            tracing::warn!(base, "using a stand-in for Google");
            Endpoints { accounts: base.clone(), api: base }
        }
        _ => Endpoints::default(),
    }
}

impl SyncState {
    /// Settle which device this is, and be ready to sync.
    pub fn new(store: &SessionStore, settings: &SettingsStore) -> SyncState {
        let state = SyncState {
            now: Mutex::new(Now::default()),
            turn: tokio::sync::Mutex::new(()),
            unanswered: Mutex::default(),
            wake: tokio::sync::Notify::new(),
            cancel: AtomicBool::new(false),
            device: RwLock::new(None),
            at: endpoints(),
        };
        if let Err(e) = state.name_device(store, settings) {
            // Everything but sync works without it.
            tracing::warn!(error = %e.message, "this device has no identity to sync under");
        }
        state
    }

    /// What the shell can say about the device.
    pub fn set_device(
        &self,
        info: Arc<dyn DeviceInfo>,
        store: &SessionStore,
        settings: &SettingsStore,
    ) {
        if let Ok(mut slot) = self.device.write() {
            *slot = Some(info);
        }
        if let Err(e) = self.name_device(store, settings) {
            tracing::warn!(error = %e.message, "could not name this device");
        }
    }

    fn info<T>(&self, ask: impl FnOnce(&dyn DeviceInfo) -> T) -> Option<T> {
        self.device.read().ok().and_then(|slot| slot.as_deref().map(ask))
    }

    /// What to call this device when the person has not said.
    ///
    /// The shell knows best. Until it has spoken, which on a phone is a moment
    /// after the core starts, the name from last time stands: a name that
    /// changed and changed back on every start would be sent to every other
    /// device each time.
    fn own_name(&self, store: &SessionStore, id: &str) -> String {
        let last_time = || {
            let known = store.devices().unwrap_or_default();
            known.into_iter().find(|(known, _)| known == id).map(|(_, name)| name)
        };
        self.info(|d| d.name())
            .flatten()
            .or_else(last_time)
            .or_else(|| std::env::var("COMPUTERNAME").ok())
            .or_else(|| std::env::var("HOSTNAME").ok())
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "This device".into())
    }

    fn name_device(&self, store: &SessionStore, settings: &SettingsStore) -> Result<(), AimError> {
        let trouble = |e: aim_agent::AgentError| {
            AimError::new(ErrorCode::StorageError, format!("settings: {e}"))
        };
        let mut saved = settings.load().map_err(trouble)?;
        let id = match &saved.sync.device_id {
            Some(id) => id.clone(),
            None => {
                let id = aim_types::SessionId::new().to_string().replacen("ses_", "dev_", 1);
                saved.sync.device_id = Some(id.clone());
                settings.save(&saved).map_err(trouble)?;
                id
            }
        };
        let name = saved.sync.device_name.clone().unwrap_or_else(|| self.own_name(store, &id));
        store.set_device(&id, &name)
    }

    fn now(&self) -> std::sync::MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Something worth sending happened, or there is time for a sync now.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Open one of the app's own links the way this device does it.
    pub fn open_link(&self, url: &str) -> Result<(), String> {
        if !crate::support::is_openable(url) {
            return Err("that is not one of this app's own links".into());
        }
        match self.info(|d| d.open_link(url)).flatten() {
            Some(done) => done,
            None => crate::support::open_link(url),
        }
    }

    fn metered(&self) -> bool {
        self.info(|d| d.metered()).unwrap_or(false)
    }
}

/// The Google client to sign in with, and who said so.
fn client(settings: &SyncSettings) -> Option<(Client, &'static str)> {
    let both = |id: Option<String>, secret: Option<String>| {
        let id = id.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())?;
        let secret = secret.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())?;
        Some(Client { id, secret })
    };
    let typed = settings.client_secret.as_ref().map(|s| s.expose().to_string());
    let env = |k: &str| std::env::var(k).ok();
    both(settings.client_id.clone(), typed)
        .map(|c| (c, "settings"))
        .or_else(|| {
            both(env("AIM_GOOGLE_CLIENT_ID"), env("AIM_GOOGLE_CLIENT_SECRET"))
                .map(|c| (c, "environment"))
        })
        .or_else(|| {
            both(
                option_env!("AIM_GOOGLE_CLIENT_ID").map(String::from),
                option_env!("AIM_GOOGLE_CLIENT_SECRET").map(String::from),
            )
            .map(|c| (c, "build"))
        })
}

fn agent_error(e: aim_agent::AgentError) -> ApiError {
    ApiError::internal(e.to_string())
}

fn load(state: &AppState) -> ApiResult<ProviderSettings> {
    state.settings.load().map_err(agent_error)
}

fn view(state: &AppState) -> ApiResult<Value> {
    let settings = load(state)?;
    let sync = &settings.sync;
    let known = client(sync);
    let handled = state.store.handled_files()?;
    // Before the lock: on a phone it is a question to Android.
    let metered = state.sync.metered();
    let now = state.sync.now();
    let connected = sync.refresh_token.is_some();
    Ok(json!({
        // Whether this build, or the person, has details to sign in with.
        "available": known.is_some(),
        "client_source": known.as_ref().map(|(_, from)| from),
        "client_id": sync.client_id,
        "connected": connected,
        "account": sync.account,
        "needs_sign_in": connected && now.signed_out,
        "device_name": sync
            .device_name
            .clone()
            .unwrap_or_else(|| state.sync.own_name(&state.store, &state.store.device_id())),
        "devices": state.store.devices()?.into_iter().map(|(id, name)| json!({
            "name": name, "this_one": id == state.store.device_id(),
        })).collect::<Vec<_>>(),
        "sign_in": now.pending.as_ref().map(|p| json!({
            "code": p.code,
            "url": p.url,
            "seconds_left": p.expires_at.saturating_duration_since(Instant::now()).as_secs(),
        })),
        "sign_in_problem": now.sign_in_problem,
        "running": now.running_since.is_some(),
        "last_good": handled.into_iter().find(|h| h.name == LAST_GOOD).map(|h| h.revision),
        "last": now.last.as_ref().map(|(at, ended)| json!({ "at": at, "ended": ended })),
        "reconciling": now.reconciling,
        "reconciled": now.reconciled,
        "recordings_on_mobile_data": sync.recordings_on_mobile_data,
        "only_when_asked": sync.only_when_asked,
        "reconcile": !sync.reconcile_off,
        "metered": metered,
        "folder": google::FOLDER,
        "manage_url": GOOGLE_ACCESS,
    }))
}

/// `GET /api/v1/sync`
pub async fn status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    view(&state).map(Json)
}

/// Body of `POST /api/v1/sync/settings`. What is missing stays as it was.
#[derive(Debug, Default, Deserialize)]
pub struct SettingsBody {
    /// What to call this device. Empty goes back to its own name.
    #[serde(default)]
    device_name: Option<String>,
    /// Let recordings go over a metered connection.
    #[serde(default)]
    recordings_on_mobile_data: Option<bool>,
    /// Sync only when asked.
    #[serde(default)]
    only_when_asked: Option<bool>,
    /// Let the AI model work out how facts that disagree fit together.
    #[serde(default)]
    reconcile: Option<bool>,
    /// The person's own Google client. Empty removes it.
    #[serde(default)]
    client_id: Option<String>,
    /// Its secret.
    #[serde(default)]
    client_secret: Option<String>,
}

/// `POST /api/v1/sync/settings`
pub async fn set_settings(
    State(state): State<AppState>,
    Json(body): Json<SettingsBody>,
) -> ApiResult<Json<Value>> {
    let mut settings = load(&state)?;
    let sync = &mut settings.sync;
    if let Some(name) = &body.device_name {
        let name = name.trim();
        if name.chars().count() > 60 || name.chars().any(char::is_control) {
            return Err(AimError::bad_request("a device name can be at most 60 characters").into());
        }
        sync.device_name = Some(name.to_string()).filter(|n| !n.is_empty());
    }
    if let Some(v) = body.recordings_on_mobile_data {
        sync.recordings_on_mobile_data = v;
    }
    if let Some(v) = body.only_when_asked {
        sync.only_when_asked = v;
    }
    if let Some(v) = body.reconcile {
        sync.reconcile_off = !v;
    }
    let mut other_client = false;
    if let Some(id) = &body.client_id {
        let id = id.trim();
        if sync.refresh_token.is_some() && sync.client_id.as_deref().unwrap_or("") != id {
            return Err(AimError::bad_request(
                "disconnect first: a sign-in only works with the details it was made with",
            )
            .into());
        }
        if !id.is_empty() && !id.ends_with(".apps.googleusercontent.com") && id != "fake-client" {
            return Err(AimError::bad_request(
                "that is not a Google client ID. It ends in .apps.googleusercontent.com",
            )
            .into());
        }
        let secret = body.client_secret.as_deref().map(str::trim).unwrap_or_default();
        if !id.is_empty() && secret.is_empty() && sync.client_secret.is_none() {
            return Err(AimError::bad_request("the client secret is needed as well").into());
        }
        other_client = true;
        sync.client_id = Some(id.to_string()).filter(|i| !i.is_empty());
        if id.is_empty() {
            sync.client_secret = None;
        } else if !secret.is_empty() {
            sync.client_secret = Some(Secret::new(secret));
        }
    }
    state.settings.save(&settings).map_err(agent_error)?;
    if body.device_name.is_some() {
        state.sync.name_device(&state.store, &state.settings)?;
    }
    if other_client {
        state.sync.now().sign_in_problem = None;
    }
    // A choice that lets waiting recordings go.
    if body.recordings_on_mobile_data == Some(true) {
        state.sync.wake();
    }
    view(&state).map(Json)
}

/// `POST /api/v1/sync/connect`: get a code for the person to type in at
/// Google, and wait for them in the background.
pub async fn connect(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let settings = load(&state)?;
    let (client, _) = client(&settings.sync).ok_or_else(|| {
        AimError::new(
            ErrorCode::PreconditionFailed,
            "sync is not set up in this build. Add a Google client in Settings first.",
        )
    })?;
    stop_waiting(&state);
    let started = google::start_sign_in(&state.sync.at, &client)
        .await
        .map_err(|e| AimError::new(ErrorCode::PreconditionFailed, e.to_string()))?;
    let (code, url, expires_at) =
        (started.user_code.clone(), started.verification_url.clone(), started.expires_at);
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move {
            let ended = google::finish_sign_in(&state.sync.at, &client, &started).await;
            let problem = match ended {
                Ok(token) => remember(&state, client, token).await.err().map(|e| e.message),
                Err(e) => Some(e.to_string()),
            };
            let good = problem.is_none();
            {
                let mut now = state.sync.now();
                now.pending = None;
                now.sign_in_problem = problem;
            }
            if good {
                state.sync.wake();
                // Straight away, whatever the setting for doing it by itself:
                // connecting is asking.
                run(&state, true).await;
            }
        })
    };
    let mut now = state.sync.now();
    now.sign_in_problem = None;
    now.pending = Some(Pending { code, url, expires_at, waiting: waiting.abort_handle() });
    drop(now);
    view(&state).map(Json)
}

/// Keep a new sign-in.
async fn remember(state: &AppState, client: Client, token: String) -> Result<(), AimError> {
    let trouble = |e: String| AimError::new(ErrorCode::StorageError, e);
    let drive = Drive::new(state.sync.at.clone(), client, token.clone())
        .map_err(|e| trouble(e.to_string()))?;
    // Only for the screen, so not worth losing the sign-in over.
    let account = drive.account().await.unwrap_or_else(|_| "your Google account".into());
    let mut settings = state.settings.load().map_err(|e| trouble(e.to_string()))?;
    if settings.sync.account.as_deref() != Some(account.as_str()) {
        // Another folder: which files were dealt with says nothing about it.
        state.store.forget_handled_files()?;
    }
    settings.sync.account = Some(account);
    settings.sync.refresh_token = Some(Secret::new(token));
    state.settings.save(&settings).map_err(|e| trouble(e.to_string()))?;
    let mut now = state.sync.now();
    now.signed_out = false;
    now.last = None;
    Ok(())
}

fn stop_waiting(state: &AppState) {
    if let Some(p) = state.sync.now().pending.take() {
        p.waiting.abort();
    }
}

/// `DELETE /api/v1/sync/connect`: stop waiting for a sign-in.
pub async fn cancel_connect(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    stop_waiting(&state);
    state.sync.now().sign_in_problem = None;
    view(&state).map(Json)
}

/// `POST /api/v1/sync/disconnect`: forget the sign-in on this device.
///
/// It is not revoked. Google's revocation ends the access of every device at
/// once, and disconnecting the laptop must not disconnect the phone. The
/// screen links to the page that does.
pub async fn disconnect(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    stop_waiting(&state);
    state.sync.cancel.store(true, Ordering::SeqCst);
    // Wait for one that is running to notice, so nothing is written after this.
    let _turn = state.sync.turn.lock().await;
    state.sync.cancel.store(false, Ordering::SeqCst);
    let mut settings = load(&state)?;
    settings.sync.refresh_token = None;
    settings.sync.account = None;
    state.settings.save(&settings).map_err(agent_error)?;
    state.store.forget_handled_files()?;
    {
        let mut now = state.sync.now();
        now.last = None;
        now.signed_out = false;
        now.sign_in_problem = None;
    }
    view(&state).map(Json)
}

/// `POST /api/v1/sync/run`: sync now. Answers at once; how it goes is in
/// `GET /api/v1/sync`.
pub async fn run_now(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    if load(&state)?.sync.refresh_token.is_none() {
        return Err(
            AimError::new(ErrorCode::PreconditionFailed, "connect a Google account first").into()
        );
    }
    if state.sync.now().running_since.is_none() {
        state.sync.now().running_since = Some(Instant::now());
        let background = state.clone();
        tokio::spawn(async move { run(&background, true).await });
    }
    view(&state).map(Json)
}

/// Clears "running" however a sync ends.
struct Running<'a>(&'a SyncState);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.now().running_since = None;
    }
}

/// One sync, and then a look at what no longer agrees.
///
/// `asked` is whether a person asked for it. Nobody having asked, it gives way
/// to a connected car.
pub async fn run(state: &AppState, asked: bool) {
    let turn = state.sync.turn.lock().await;
    let running = Running(&state.sync);
    state.sync.now().running_since = Some(Instant::now());
    let Ok(settings) = state.settings.load() else { return };
    let sync = &settings.sync;
    let (Some(token), Some((client, _))) = (&sync.refresh_token, client(sync)) else { return };
    if !asked && (sync.only_when_asked || state.is_connected()) {
        return;
    }

    let ended = attempt(state, client, token.expose().to_string(), sync, asked).await;
    let at = aim_types::now().to_rfc3339();
    let ended = match ended {
        Ok(report) => {
            tracing::info!(?report, "synced");
            if !report.stopped {
                let good =
                    HandledFile { name: LAST_GOOD.into(), revision: at.clone(), problem: None };
                let _ = state.store.note_handled(&good);
            }
            state.sync.now().signed_out = false;
            Ended::Done(report)
        }
        Err(e) => {
            tracing::warn!(error = %e, "a sync did not finish");
            state.sync.now().signed_out = e == SyncError::SignedOut;
            Ended::Failed { why: e.to_string() }
        }
    };
    state.sync.now().last = Some((at, ended));

    // A model can take minutes. The sync itself is over.
    drop(running);
    drop(turn);

    if !sync.reconcile_off && (asked || !state.is_connected()) {
        state.sync.now().reconciling = true;
        let looked = crate::knowledge_routes::reconcile(state, asked).await;
        // What was decided is for the other devices too. Only when something
        // was, or this would go round for ever.
        if looked.settled + looked.asking > 0 {
            state.sync.wake();
        }
        let mut now = state.sync.now();
        now.reconciling = false;
        now.reconciled = Some(looked);
    }
}

async fn attempt(
    state: &AppState,
    client: Client,
    token: String,
    sync: &SyncSettings,
    asked: bool,
) -> Result<Report, SyncError> {
    let drive = Drive::new(state.sync.at.clone(), client, token)?;
    let mut options = Options::all(state.work_dir());
    options.recordings = sync.recordings_on_mobile_data || !state.sync.metered();
    if state.is_connected() {
        // The newest session is the one being recorded.
        options.recording = state.store.shareable_sessions()?.pop().map(|s| s.id);
    }
    let watched = state.clone();
    options.stop = Arc::new(move || {
        watched.sync.cancel.load(Ordering::SeqCst) || (!asked && watched.is_connected())
    });
    aim_sync::sync_once(&state.store, &drive, &options).await
}

/// Sync by itself for as long as the app runs. For the shells; a test calls
/// what it wants to happen.
pub async fn keep_in_step(state: AppState) {
    tokio::time::sleep(AFTER_OPENING).await;
    loop {
        run(&state, false).await;
        tokio::select! {
            () = tokio::time::sleep(EVERY) => {}
            () = state.sync.wake.notified() => {
                // Let what woke it finish, and several wakes be one.
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Phone;
    impl DeviceInfo for Phone {
        fn name(&self) -> Option<String> {
            Some("Pixel 9".into())
        }
        fn metered(&self) -> bool {
            true
        }
    }

    /// The shell says what a phone is called a moment after the core starts.
    /// If the core guessed until then, the name would change twice on every
    /// start and be sent to every other device each time.
    #[test]
    fn starting_again_does_not_rename_the_device() {
        let dir = tempfile::tempdir().unwrap();
        let settings = SettingsStore::with_credentials(
            dir.path().join("providers.json"),
            Box::new(aim_agent::credentials::NoCredentialStore),
        );
        let store = SessionStore::open_in_memory().unwrap();
        let first = SyncState::new(&store, &settings);
        first.set_device(Arc::new(Phone), &store, &settings);
        assert_eq!(store.devices().unwrap()[0].1, "Pixel 9");
        assert!(first.metered());
        let before = store.knowledge_fingerprint().unwrap();

        let again = SyncState::new(&store, &settings);
        assert_eq!(store.devices().unwrap()[0].1, "Pixel 9", "before the shell has spoken");
        again.set_device(Arc::new(Phone), &store, &settings);
        assert_eq!(store.knowledge_fingerprint().unwrap(), before, "nothing to send");
    }
}
