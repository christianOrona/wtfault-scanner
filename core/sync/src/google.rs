//! Google: signing in, and a folder in Drive to keep files in.
//!
//! # Why the sign-in for devices
//!
//! Drive appears to show an app's files only to the OAuth client that made
//! them. Google's own page says "files that you open with an app", and people
//! who used one client for Android and another for the desktop report that
//! each saw an empty folder. So every platform has to use one client, and the
//! sign-in for devices is the one that works the same way on all of them: the
//! app shows a code, and the person types it in at google.com/device.
//!
//! # What it may touch
//!
//! `drive.file` and nothing else: files this app made, or that the person
//! opened with it. The rest of the Drive is out of reach, and Google says so
//! on the page where access is given.
//!
//! # The client secret
//!
//! Google issues one with this kind of client and expects it in requests. In
//! an app people install it cannot be a secret, and nothing here relies on it
//! being one: what protects an account is the refresh token, which stays on
//! the device.

use crate::remote::{Remote, RemoteFile, SyncError};
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// The one permission asked for.
pub const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

/// What the folder is called. A person can rename it; it is found by its mark.
pub const FOLDER: &str = "WTFault";

/// The note that marks this app's files, and what kind they are.
const MARK: &str = "wtfault";

/// How long one request may take. Recordings can be large and phones slow.
const PATIENCE: Duration = Duration::from_secs(300);

/// Where Google answers. Replaced in tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// Sign-in and tokens.
    pub accounts: String,
    /// Drive.
    pub api: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            accounts: "https://oauth2.googleapis.com".into(),
            api: "https://www.googleapis.com".into(),
        }
    }
}

/// The app as Google knows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Client {
    /// The client id.
    pub id: String,
    /// The client secret. See the module comment.
    pub secret: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("id", &self.id).finish_non_exhaustive()
    }
}

/// A sign-in under way: what to show, and what to wait with.
#[derive(Clone)]
pub struct SignIn {
    /// The code to type in. Shown exactly as it is.
    pub user_code: String,
    /// Where to type it.
    pub verification_url: String,
    /// When it stops being any use.
    pub expires_at: Instant,
    interval: Duration,
    device_code: String,
}

/// How waiting for a sign-in ended.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignInError {
    /// The person said no.
    #[error("Access was not given.")]
    Denied,
    /// The code ran out.
    #[error("The code ran out before it was used. Start again for a new one.")]
    Expired,
    /// Signed in, with the one permission left unticked.
    #[error(
        "You signed in, but the permission to use the WTFault folder was left unticked. Connect \
         again and tick it."
    )]
    NotAllowed,
    /// Google does not know the client, or it is not the right kind.
    #[error("Google does not accept this app's sign-in details: {0}")]
    Client(String),
    /// Google could not be reached, or was busy.
    #[error("{0}")]
    Trouble(SyncError),
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    #[serde(alias = "verification_uri")]
    verification_url: String,
    expires_in: u64,
    #[serde(default)]
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Deserialize, Default)]
struct Refusal {
    #[serde(default, alias = "error_code")]
    error: String,
    #[serde(default)]
    error_description: String,
}

impl Refusal {
    fn said(&self) -> String {
        match self.error_description.trim() {
            "" => self.error.clone(),
            words => words.to_string(),
        }
    }
}

fn http() -> Result<reqwest::Client, SyncError> {
    reqwest::Client::builder()
        .timeout(PATIENCE)
        .connect_timeout(Duration::from_secs(20))
        // Nothing here is ever answered with one, and a token must not follow
        // one somewhere else.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| SyncError::Local(e.to_string()))
}

/// What went wrong, without the address: it can hold an upload's own key.
fn unreachable(e: reqwest::Error) -> SyncError {
    let e = e.without_url();
    SyncError::Offline(if e.is_timeout() { "it took too long".into() } else { e.to_string() })
}

/// Ask Google for a code to show.
pub async fn start_sign_in(at: &Endpoints, client: &Client) -> Result<SignIn, SignInError> {
    let answer = http()
        .map_err(SignInError::Trouble)?
        .post(format!("{}/device/code", at.accounts))
        .form(&[("client_id", client.id.as_str()), ("scope", SCOPE)])
        .send()
        .await
        .map_err(|e| SignInError::Trouble(unreachable(e)))?;
    let status = answer.status();
    if !status.is_success() {
        let refusal: Refusal = answer.json().await.unwrap_or_default();
        return Err(match status.as_u16() {
            403 if refusal.error.contains("rate_limit") => {
                SignInError::Trouble(SyncError::TryLater)
            }
            500.. => SignInError::Trouble(SyncError::TryLater),
            _ => SignInError::Client(refusal.said()),
        });
    }
    let code: DeviceCode = answer.json().await.map_err(|e| SignInError::Trouble(unreachable(e)))?;
    // It is opened in a browser when the person taps it.
    if !code.verification_url.starts_with("https://") && *at == Endpoints::default() {
        return Err(SignInError::Client("it gave an address that is not secure".into()));
    }
    Ok(SignIn {
        user_code: code.user_code,
        verification_url: code.verification_url,
        expires_at: Instant::now() + Duration::from_secs(code.expires_in),
        interval: Duration::from_secs(code.interval.unwrap_or(5).max(1)),
        device_code: code.device_code,
    })
}

/// Wait until the person has used the code, and return the refresh token.
///
/// Dropping the future is how to stop waiting.
pub async fn finish_sign_in(
    at: &Endpoints,
    client: &Client,
    started: &SignIn,
) -> Result<String, SignInError> {
    let http = http().map_err(SignInError::Trouble)?;
    let mut interval = started.interval;
    loop {
        tokio::time::sleep(interval).await;
        if Instant::now() >= started.expires_at {
            return Err(SignInError::Expired);
        }
        let answer = http
            .post(format!("{}/token", at.accounts))
            .form(&[
                ("client_id", client.id.as_str()),
                ("client_secret", client.secret.as_str()),
                ("device_code", started.device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await;
        // A phone drops its connection when it changes network, and the person
        // is in another app meanwhile. The code is still good.
        let Ok(answer) = answer else { continue };
        if answer.status().is_success() {
            let tokens: Tokens =
                answer.json().await.map_err(|e| SignInError::Trouble(unreachable(e)))?;
            let allowed = tokens.scope.as_deref().unwrap_or(SCOPE);
            if !allowed.split_whitespace().any(|s| s == SCOPE) {
                return Err(SignInError::NotAllowed);
            }
            return tokens.refresh_token.ok_or_else(|| {
                SignInError::Client("it gave no lasting access to this kind of app".into())
            });
        }
        if answer.status().is_server_error() {
            continue;
        }
        let refusal: Refusal = answer.json().await.unwrap_or_default();
        match refusal.error.as_str() {
            "authorization_pending" => {}
            "slow_down" => interval += Duration::from_secs(5),
            "access_denied" => return Err(SignInError::Denied),
            "expired_token" | "invalid_grant" => return Err(SignInError::Expired),
            _ => return Err(SignInError::Client(refusal.said())),
        }
    }
}

struct Access {
    token: String,
    until: Instant,
}

/// A person's Drive, as far as this app may see it.
pub struct Drive {
    at: Endpoints,
    client: Client,
    refresh_token: String,
    http: reqwest::Client,
    access: Mutex<Option<Access>>,
    folder: Mutex<Option<String>>,
}

#[derive(Deserialize)]
struct Listed {
    #[serde(default)]
    files: Vec<DriveFile>,
    #[serde(default, rename = "nextPageToken")]
    next: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveFile {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    md5_checksum: Option<String>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    app_properties: BTreeMap<String, String>,
}

/// The fields asked for, everywhere a file is described.
const FIELDS: &str = "id,name,md5Checksum,size,appProperties";

impl From<DriveFile> for RemoteFile {
    fn from(f: DriveFile) -> Self {
        RemoteFile {
            revision: f.md5_checksum.unwrap_or_default(),
            size: f.size.and_then(|s| s.parse().ok()).unwrap_or(0),
            id: f.id,
            name: f.name,
            notes: f.app_properties,
        }
    }
}

/// What Drive meant by an error.
fn meaning(status: u16, body: &str) -> SyncError {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let reason = v["error"]["errors"][0]["reason"].as_str().unwrap_or_default();
    match (status, reason) {
        (401, _) => SyncError::SignedOut,
        (_, "storageQuotaExceeded") => SyncError::Full,
        (_, "rateLimitExceeded" | "userRateLimitExceeded" | "dailyLimitExceeded")
        | (408 | 429 | 500.., _) => SyncError::TryLater,
        _ => SyncError::Refused(
            v["error"]["message"].as_str().map_or(format!("status {status}"), String::from),
        ),
    }
}

impl Drive {
    /// The Drive this refresh token gives access to.
    pub fn new(at: Endpoints, client: Client, refresh_token: String) -> Result<Drive, SyncError> {
        Ok(Drive {
            at,
            client,
            refresh_token,
            http: http()?,
            access: Mutex::new(None),
            folder: Mutex::new(None),
        })
    }

    async fn token(&self) -> Result<String, SyncError> {
        let mut slot = self.access.lock().await;
        if let Some(a) = slot.as_ref().filter(|a| a.until > Instant::now()) {
            return Ok(a.token.clone());
        }
        let answer = self
            .http
            .post(format!("{}/token", self.at.accounts))
            .form(&[
                ("client_id", self.client.id.as_str()),
                ("client_secret", self.client.secret.as_str()),
                ("refresh_token", self.refresh_token.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await
            .map_err(unreachable)?;
        let status = answer.status();
        if !status.is_success() {
            let refusal: Refusal = answer.json().await.unwrap_or_default();
            return Err(match refusal.error.as_str() {
                "invalid_grant" => SyncError::SignedOut,
                _ if status.is_server_error() || status.as_u16() == 429 => SyncError::TryLater,
                _ => SyncError::Refused(refusal.said()),
            });
        }
        let tokens: Tokens = answer.json().await.map_err(unreachable)?;
        // A little early, so one is never used as it runs out.
        let good_for = Duration::from_secs(tokens.expires_in.unwrap_or(3600).saturating_sub(60));
        let token = tokens.access_token;
        *slot = Some(Access { token: token.clone(), until: Instant::now() + good_for });
        Ok(token)
    }

    /// Send a request until it is answered with something other than "later".
    ///
    /// A 401 with a token believed good is tried once more with a new one:
    /// tokens can be withdrawn early, and only a refused refresh means the
    /// person has to do something.
    async fn send(
        &self,
        make: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, SyncError> {
        let mut renewed = false;
        let mut wait = Duration::from_millis(500);
        let mut tries = 0;
        loop {
            let token = self.token().await?;
            let answer = make(&self.http).bearer_auth(token).send().await.map_err(unreachable)?;
            let status = answer.status().as_u16();
            if answer.status().is_success() {
                return Ok(answer);
            }
            let said = answer.text().await.unwrap_or_default();
            match meaning(status, &said) {
                SyncError::SignedOut if !renewed => {
                    renewed = true;
                    *self.access.lock().await = None;
                }
                SyncError::TryLater if tries < 3 => {
                    tries += 1;
                    tokio::time::sleep(wait).await;
                    wait *= 3;
                }
                other => return Err(other),
            }
        }
    }

    /// Whose Drive it is, for the screen. Kept on the device.
    pub async fn account(&self) -> Result<String, SyncError> {
        let url = format!("{}/drive/v3/about", self.at.api);
        let answer = self.send(|h| h.get(&url).query(&[("fields", "user(emailAddress)")])).await?;
        let v: serde_json::Value = answer.json().await.map_err(unreachable)?;
        Ok(v["user"]["emailAddress"].as_str().unwrap_or("your Google account").to_string())
    }

    async fn find(&self, marked: &str) -> Result<Vec<DriveFile>, SyncError> {
        let url = format!("{}/drive/v3/files", self.at.api);
        let query = format!(
            "appProperties has {{ key='{MARK}' and value='{marked}' }} and trashed = false"
        );
        let fields = format!("nextPageToken,files({FIELDS})");
        let mut found = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let answer = self
                .send(|h| {
                    let mut ask = vec![
                        ("q", query.as_str()),
                        ("fields", fields.as_str()),
                        ("pageSize", "1000"),
                        ("orderBy", "createdTime"),
                    ];
                    if let Some(p) = &page {
                        ask.push(("pageToken", p));
                    }
                    h.get(&url).query(&ask)
                })
                .await?;
            let listed: Listed = answer.json().await.map_err(unreachable)?;
            found.extend(listed.files);
            page = listed.next;
            if page.is_none() {
                return Ok(found);
            }
        }
    }

    /// The folder's id, making it the first time.
    ///
    /// Two devices connecting at the same moment can each make one. That is
    /// untidy and harmless: files are found by their mark, not their folder.
    async fn folder(&self) -> Result<String, SyncError> {
        let mut slot = self.folder.lock().await;
        if let Some(id) = slot.as_ref() {
            return Ok(id.clone());
        }
        let id = match self.find("folder").await?.into_iter().next() {
            Some(f) => f.id,
            None => {
                let url = format!("{}/drive/v3/files", self.at.api);
                let about = serde_json::json!({
                    "name": FOLDER,
                    "mimeType": "application/vnd.google-apps.folder",
                    "description": "What WTFault has learned about your cars, shared between \
                                    your devices. Deleting this folder does not delete anything \
                                    from the app.",
                    "appProperties": { MARK: "folder" },
                });
                let answer =
                    self.send(|h| h.post(&url).query(&[("fields", FIELDS)]).json(&about)).await?;
                answer.json::<DriveFile>().await.map_err(unreachable)?.id
            }
        };
        *slot = Some(id.clone());
        Ok(id)
    }
}

#[async_trait]
impl Remote for Drive {
    async fn list(&self) -> Result<Vec<RemoteFile>, SyncError> {
        Ok(self.find("file").await?.into_iter().map(RemoteFile::from).collect())
    }

    async fn download(&self, file: &RemoteFile) -> Result<Vec<u8>, SyncError> {
        let url = format!("{}/drive/v3/files/{}", self.at.api, file.id);
        let answer = self.send(|h| h.get(&url).query(&[("alt", "media")])).await?;
        Ok(answer.bytes().await.map_err(unreachable)?.to_vec())
    }

    async fn upload(
        &self,
        name: &str,
        notes: &BTreeMap<String, String>,
        content: Vec<u8>,
        replacing: Option<&RemoteFile>,
    ) -> Result<RemoteFile, SyncError> {
        let mut marked = notes.clone();
        marked.insert(MARK.into(), "file".into());
        let mut about = serde_json::json!({ "name": name, "appProperties": marked });
        let mut url = format!("{}/upload/drive/v3/files", self.at.api);
        match replacing {
            Some(old) => url.push_str(&format!("/{}", old.id)),
            None => about["parents"] = serde_json::json!([self.folder().await?]),
        }
        let started = self
            .send(|h| {
                match replacing {
                    Some(_) => h.patch(&url),
                    None => h.post(&url),
                }
                .query(&[("uploadType", "resumable"), ("fields", FIELDS)])
                .header("X-Upload-Content-Type", "application/gzip")
                .header("X-Upload-Content-Length", content.len().to_string())
                .json(&about)
            })
            .await?;
        let to = started
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            // The token goes with it, so it goes nowhere else.
            .filter(|to| to.starts_with(&format!("{}/", self.at.api)))
            .ok_or_else(|| SyncError::Refused("it gave nowhere to upload to".into()))?
            .to_string();
        let answer = self.send(|h| h.put(&to).body(content.clone())).await?;
        Ok(answer.json::<DriveFile>().await.map_err(unreachable)?.into())
    }

    async fn discard(&self, file: &RemoteFile) -> Result<(), SyncError> {
        let url = format!("{}/drive/v3/files/{}", self.at.api, file.id);
        let gone = serde_json::json!({ "trashed": true });
        match self.send(|h| h.patch(&url).json(&gone)).await {
            // Already gone is what was wanted.
            Ok(_) => Ok(()),
            Err(SyncError::Refused(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
