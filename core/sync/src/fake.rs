//! A stand-in for Google, for tests and for trying a sync without an account.
//!
//! It answers the few requests [`crate::google`] makes the way Google's pages
//! say Google does, and it is strict where being lax would hide a mistake: a
//! token has to be one it issued and not withdrawn, a client only sees files
//! made by that same client, and an upload has to be started before it is
//! sent.

use crate::google::{Client, Endpoints, SCOPE};
use axum::body::Bytes;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

type Params = HashMap<String, String>;

/// A file as it is kept.
#[derive(Debug, Clone)]
pub struct Kept {
    /// Its id.
    pub id: String,
    /// The client that made it, and the only one that sees it.
    pub client: String,
    /// Its name.
    pub name: String,
    /// The folder it is in.
    pub parent: Option<String>,
    /// Whether it was thrown away.
    pub trashed: bool,
    /// The app's own notes on it.
    pub notes: BTreeMap<String, String>,
    /// What is in it.
    pub content: Vec<u8>,
    /// Counts up with every change of content.
    pub version: u64,
}

#[derive(Default)]
struct Inner {
    url: String,
    next: u64,
    /// Device code, to the code shown and what became of it.
    codes: HashMap<String, (String, String, Option<bool>)>,
    /// Refresh token, to its client.
    refresh: HashMap<String, String>,
    /// Access token, to its client.
    access: HashMap<String, String>,
    files: Vec<Kept>,
    uploads: HashMap<String, (Option<String>, String, Value)>,
    /// Answers to give to Drive requests before the real ones.
    trouble: Vec<(u16, String)>,
    /// Files per page of a listing.
    page: usize,
    scope: Option<String>,
    drive_requests: u64,
}

/// The running stand-in.
#[derive(Clone)]
pub struct FakeGoogle(Arc<Mutex<Inner>>);

impl FakeGoogle {
    /// Start one on a free port of this machine.
    pub async fn start() -> std::io::Result<FakeGoogle> {
        FakeGoogle::start_on("127.0.0.1:0").await
    }

    /// Start one at an address.
    pub async fn start_on(address: &str) -> std::io::Result<FakeGoogle> {
        let listener = tokio::net::TcpListener::bind(address).await?;
        let google = FakeGoogle(Arc::new(Mutex::new(Inner {
            url: format!("http://{}", listener.local_addr()?),
            page: 2,
            ..Inner::default()
        })));
        let app = Router::new()
            .route("/device/code", post(device_code))
            .route("/device", get(device_page).post(device_answer))
            .route("/token", post(token))
            .route("/drive/v3/about", get(about))
            .route("/drive/v3/files", get(list).post(make))
            .route("/drive/v3/files/{id}", get(download).patch(change))
            .route("/upload/drive/v3/files", post(begin))
            .route("/upload/drive/v3/files/{id}", axum::routing::patch(begin_over))
            .route("/upload/session/{id}", put(finish))
            .layer(axum::extract::DefaultBodyLimit::disable())
            .with_state(google.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Ok(google)
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Where it answers.
    pub fn endpoints(&self) -> Endpoints {
        let url = self.inner().url.clone();
        Endpoints { accounts: url.clone(), api: url }
    }

    /// Details it accepts.
    pub fn client() -> Client {
        Client { id: "fake-client".into(), secret: "fake-secret".into() }
    }

    /// The person types the code in and says yes, or no.
    pub fn answer(&self, user_code: &str, yes: bool) -> bool {
        let mut inner = self.inner();
        let found = inner.codes.values_mut().find(|(shown, _, _)| shown == user_code);
        found.map(|c| c.2 = Some(yes)).is_some()
    }

    /// The person leaves the permission unticked.
    pub fn grant_only(&self, scope: &str) {
        self.inner().scope = Some(scope.into());
    }

    /// Withdraw every access token, as happens when one runs out.
    pub fn expire_access(&self) {
        self.inner().access.clear();
    }

    /// The person removes the app's access from their account.
    pub fn remove_access(&self) {
        let mut inner = self.inner();
        inner.access.clear();
        inner.refresh.clear();
    }

    /// Answer the next Drive requests with these instead.
    pub fn trouble(&self, answers: &[(u16, &str)]) {
        self.inner().trouble =
            answers.iter().rev().map(|(s, reason)| (*s, reason.to_string())).collect();
    }

    /// Everything kept, thrown away or not.
    pub fn files(&self) -> Vec<Kept> {
        self.inner().files.clone()
    }

    /// Change a kept file behind everybody's back.
    pub fn tamper(&self, name: &str, change: impl FnOnce(&mut Kept)) {
        if let Some(f) = self.inner().files.iter_mut().find(|f| f.name == name) {
            change(f);
            f.version += 1;
        }
    }

    /// How many Drive requests it has had.
    pub fn drive_requests(&self) -> u64 {
        self.inner().drive_requests
    }
}

impl Inner {
    fn id(&mut self, what: &str) -> String {
        self.next += 1;
        format!("{what}-{}", self.next)
    }
}

fn refuse(status: u16, error: &str) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
    (status, Json(json!({ "error": error }))).into_response()
}

fn drive_error(status: u16, reason: &str) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
    let body = json!({ "error": {
        "code": status.as_u16(), "message": format!("fake: {reason}"),
        "errors": [{ "reason": reason }],
    }});
    (status, Json(body)).into_response()
}

async fn device_code(State(g): State<FakeGoogle>, Form(p): Form<Params>) -> Response {
    let mut g = g.inner();
    if p.get("client_id").map(String::as_str) != Some("fake-client") {
        return refuse(401, "invalid_client");
    }
    if p.get("scope").map(String::as_str) != Some(SCOPE) {
        return refuse(400, "invalid_scope");
    }
    let code = g.id("device");
    let shown = format!("FAKE-{:04}", g.next);
    g.codes.insert(code.clone(), (shown.clone(), p["client_id"].clone(), None));
    Json(json!({
        "device_code": code, "user_code": shown, "expires_in": 1800, "interval": 1,
        "verification_url": format!("{}/device", g.url),
    }))
    .into_response()
}

async fn device_page() -> Html<&'static str> {
    Html(
        "<!doctype html><title>Fake Google</title><h1>Fake Google</h1><form method=post>\
         <input name=code placeholder=Code autofocus><button name=yes value=1>Allow</button>\
         <button name=yes value=0>Deny</button></form>",
    )
}

async fn device_answer(State(g): State<FakeGoogle>, Form(p): Form<Params>) -> &'static str {
    let code = p.get("code").map(|c| c.trim().to_string()).unwrap_or_default();
    match g.answer(&code, p.get("yes").map(String::as_str) == Some("1")) {
        true => "Done. Go back to the app.",
        false => "No such code.",
    }
}

async fn token(State(g): State<FakeGoogle>, Form(p): Form<Params>) -> Response {
    let mut g = g.inner();
    let get = |k: &str| p.get(k).cloned().unwrap_or_default();
    if get("client_id") != "fake-client" || get("client_secret") != "fake-secret" {
        return refuse(401, "invalid_client");
    }
    let scope = g.scope.clone().unwrap_or_else(|| SCOPE.into());
    if get("grant_type") == "refresh_token" {
        if !g.refresh.contains_key(&get("refresh_token")) {
            return refuse(400, "invalid_grant");
        }
        let access = g.id("access");
        g.access.insert(access.clone(), get("client_id"));
        return Json(json!({ "access_token": access, "expires_in": 3600, "scope": scope }))
            .into_response();
    }
    match g.codes.get(&get("device_code")).map(|c| c.2) {
        None => refuse(400, "expired_token"),
        Some(None) => refuse(428, "authorization_pending"),
        Some(Some(false)) => refuse(403, "access_denied"),
        Some(Some(true)) => {
            g.codes.remove(&get("device_code"));
            let (access, refresh) = (g.id("access"), g.id("refresh"));
            g.access.insert(access.clone(), get("client_id"));
            g.refresh.insert(refresh.clone(), get("client_id"));
            Json(json!({
                "access_token": access, "expires_in": 3600, "refresh_token": refresh,
                "scope": scope, "token_type": "Bearer",
            }))
            .into_response()
        }
    }
}

/// The client a Drive request comes from, or the answer to turn it away with.
#[allow(clippy::result_large_err)]
fn caller(g: &mut Inner, headers: &HeaderMap) -> Result<String, Response> {
    g.drive_requests += 1;
    if let Some((status, reason)) = g.trouble.pop() {
        return Err(drive_error(status, &reason));
    }
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .and_then(|t| g.access.get(t).cloned())
        .ok_or_else(|| drive_error(401, "authError"))
}

fn described(f: &Kept) -> Value {
    json!({
        "id": f.id, "name": f.name, "appProperties": f.notes,
        "size": f.content.len().to_string(), "md5Checksum": format!("v{}", f.version),
    })
}

async fn about(State(g): State<FakeGoogle>, headers: HeaderMap) -> Response {
    match caller(&mut g.inner(), &headers) {
        Ok(_) => Json(json!({ "user": { "emailAddress": "someone@example.com" } })).into_response(),
        Err(no) => no,
    }
}

async fn list(
    State(g): State<FakeGoogle>,
    Query(p): Query<Params>,
    headers: HeaderMap,
) -> Response {
    let mut g = g.inner();
    let client = match caller(&mut g, &headers) {
        Ok(c) => c,
        Err(no) => return no,
    };
    // The one shape of question the app asks.
    let q = p.get("q").cloned().unwrap_or_default();
    let Some(value) = q
        .strip_prefix("appProperties has { key='wtfault' and value='")
        .and_then(|r| r.strip_suffix("' } and trashed = false"))
    else {
        return drive_error(400, "invalid");
    };
    let all: Vec<Value> = g
        .files
        .iter()
        .filter(|f| {
            f.client == client
                && !f.trashed
                && f.notes.get("wtfault").map(String::as_str) == Some(value)
        })
        .map(described)
        .collect();
    let from: usize = p.get("pageToken").and_then(|t| t.parse().ok()).unwrap_or(0);
    let to = (from + g.page).min(all.len());
    let mut answer = json!({ "files": all[from.min(to)..to] });
    if to < all.len() {
        answer["nextPageToken"] = json!(to.to_string());
    }
    Json(answer).into_response()
}

fn new_file(g: &mut Inner, client: String, about: &Value, content: Vec<u8>) -> Kept {
    let f = Kept {
        id: g.id("file"),
        client,
        name: about["name"].as_str().unwrap_or_default().into(),
        parent: about["parents"][0].as_str().map(String::from),
        trashed: false,
        notes: serde_json::from_value(about["appProperties"].clone()).unwrap_or_default(),
        content,
        version: 1,
    };
    g.files.push(f.clone());
    f
}

async fn make(
    State(g): State<FakeGoogle>,
    headers: HeaderMap,
    Json(about): Json<Value>,
) -> Response {
    let mut g = g.inner();
    match caller(&mut g, &headers) {
        Ok(client) => {
            Json(described(&new_file(&mut g, client, &about, Vec::new()))).into_response()
        }
        Err(no) => no,
    }
}

async fn download(
    State(g): State<FakeGoogle>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let mut g = g.inner();
    match caller(&mut g, &headers) {
        Ok(client) => match g.files.iter().find(|f| f.id == id && f.client == client) {
            Some(f) => f.content.clone().into_response(),
            None => drive_error(404, "notFound"),
        },
        Err(no) => no,
    }
}

async fn change(
    State(g): State<FakeGoogle>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(to): Json<Value>,
) -> Response {
    let mut g = g.inner();
    match caller(&mut g, &headers) {
        Ok(client) => match g.files.iter_mut().find(|f| f.id == id && f.client == client) {
            Some(f) => {
                f.trashed = to["trashed"].as_bool().unwrap_or(f.trashed);
                Json(described(f)).into_response()
            }
            None => drive_error(404, "notFound"),
        },
        Err(no) => no,
    }
}

fn begun(g: &mut Inner, client: String, over: Option<String>, about: Value) -> Response {
    let id = g.id("upload");
    let to = format!("{}/upload/session/{id}", g.url);
    g.uploads.insert(id, (over, client, about));
    ([("location", to)], "").into_response()
}

async fn begin(
    State(g): State<FakeGoogle>,
    headers: HeaderMap,
    Json(about): Json<Value>,
) -> Response {
    let mut g = g.inner();
    match caller(&mut g, &headers) {
        Ok(client) => begun(&mut g, client, None, about),
        Err(no) => no,
    }
}

async fn begin_over(
    State(g): State<FakeGoogle>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(about): Json<Value>,
) -> Response {
    let mut g = g.inner();
    match caller(&mut g, &headers) {
        Ok(client) if g.files.iter().any(|f| f.id == id && f.client == client) => {
            begun(&mut g, client, Some(id), about)
        }
        Ok(_) => drive_error(404, "notFound"),
        Err(no) => no,
    }
}

async fn finish(
    State(g): State<FakeGoogle>,
    Path(id): Path<String>,
    headers: HeaderMap,
    content: Bytes,
) -> Response {
    let mut g = g.inner();
    if let Err(no) = caller(&mut g, &headers) {
        return no;
    }
    let Some((over, client, about)) = g.uploads.remove(&id) else {
        return drive_error(404, "notFound");
    };
    let content = content.to_vec();
    if let Some(over) = over {
        let Some(f) = g.files.iter_mut().find(|f| f.id == over) else {
            return drive_error(404, "notFound");
        };
        f.content = content;
        f.version += 1;
        f.notes = serde_json::from_value(about["appProperties"].clone()).unwrap_or_default();
        return Json(described(f)).into_response();
    }
    Json(described(&new_file(&mut g, client, &about, content))).into_response()
}
