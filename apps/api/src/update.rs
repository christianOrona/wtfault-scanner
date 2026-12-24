//! Checking GitHub for a newer release, and installing one.
//!
//! # Why this is not silent
//!
//! "Automatic update" is two things, and only one of them should happen without
//! being asked. Checking is harmless and happens on its own. Downloading an
//! executable and running it is neither harmless nor reversible, so it needs a
//! person to press something — the same standard every other write in this app
//! is held to. An app that silently replaces its own binary is indistinguishable
//! from one that has been compromised into doing so.
//!
//! # What is trusted
//!
//! The repository is a compile-time constant, the asset must come from GitHub's
//! own hosts, the downloaded size must match what the release metadata
//! promised, and the bytes must hash to the SHA-256 the release publishes for
//! them: the digest GitHub's API reports for the asset, and the line for it in
//! the release's `SHA256SUMS.txt`, each one checked when it is there, and at
//! least one required. Both come from responses other than the download, so a
//! download cut short, corrupted or swapped on the way is caught; neither
//! survives the release itself being replaced, because whoever can do that
//! can rewrite them too. A separate Ed25519 key pinned at build time
//! authenticates the release tag, installer name and exact file digest.
//! Recheck the signed digest under a Windows sharing lock through spawn.

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Where releases come from. A constant, so a redirected or user-supplied URL
/// cannot become the source of something this app executes.
const REPO: &str = "christianOrona/wtfault-scanner";

/// Hosts a release asset may be served from.
///
/// `github.com` is the one that matters and was the one missing. Every asset
/// GitHub reports carries a `browser_download_url` of the form
/// `https://github.com/{owner}/{repo}/releases/download/{tag}/{name}`, which
/// then redirects to the CDN — so an allowlist of CDN hosts alone rejects
/// every real download while passing a test suite full of CDN URLs. Measured
/// on 2026-09-11: the 0.3.1 banner offered 0.3.2, the person pressed the
/// button, and the app refused its own installer.
const ALLOWED_HOSTS: [&str; 3] =
    ["api.github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];

/// How long to stay alive after starting the installer.
///
/// Long enough for an HTTP response to cross the loopback interface, short
/// enough that nobody can reach the installer's first page before this process
/// is gone — that page is where the old version gets removed, and removing it
/// requires these files to be free.
const QUIT_DELAY: Duration = Duration::from_millis(750);

/// The version this build reports.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// What a check found.
#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    /// The version running now.
    pub current: String,
    /// The newest release found, when the check succeeded.
    pub latest: Option<String>,
    /// Whether `latest` is newer than `current`.
    pub update_available: bool,
    /// Release notes, so a person can see what they would be installing.
    pub notes: Option<String>,
    /// Direct link to the release page.
    pub url: Option<String>,
    /// Size of the installer in bytes.
    pub size: Option<u64>,
    /// Why the check could not be completed, when it could not.
    pub error: Option<String>,
}

impl UpdateStatus {
    fn failed(reason: impl Into<String>) -> Self {
        UpdateStatus {
            current: current_version().to_string(),
            latest: None,
            update_available: false,
            notes: None,
            url: None,
            size: None,
            error: Some(reason.into()),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize, Clone)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    /// `sha256:<hex>`, which GitHub computes for every asset it holds. Absent
    /// on assets uploaded before GitHub began reporting it.
    #[serde(default)]
    digest: Option<String>,
}

/// The file a release lists every asset's SHA-256 in, written by the release
/// workflow with `sha256sum`.
const CHECKSUMS: &str = "SHA256SUMS.txt";

/// A SHA-256 the release states for the installer, and where it was stated.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Expected {
    source: &'static str,
    hex: String,
}

/// The hex of a GitHub asset digest, when it is a SHA-256.
fn api_digest(asset: &Asset) -> Option<String> {
    let hex = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    is_sha256_hex(hex).then(|| hex.to_ascii_lowercase())
}

/// The line for `name` in a `sha256sum` listing: `<hex>  <name>`, or
/// `<hex> *<name>` when it was written in binary mode.
fn listed_digest(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hex, rest) = line.trim_end_matches('\r').split_once(char::is_whitespace)?;
        let file = rest.trim_start().trim_start_matches('*');
        (file == name && is_sha256_hex(hex)).then(|| hex.to_ascii_lowercase())
    })
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sha256_hex(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether `bytes` are what the release says they are. Every stated digest
/// must match, and there must be at least one: an installer nobody vouched
/// for is not saved, because the next thing done with it is running it.
/// Returns where the digest that matched came from.
fn verify(bytes: &[u8], name: &str, expected: &[Expected]) -> Result<Vec<&'static str>, String> {
    if expected.is_empty() {
        return Err(format!(
            "the release states no SHA-256 for {name}: GitHub reported no digest for it and \
             {CHECKSUMS} does not list it. It was not saved."
        ));
    }
    let actual = sha256_hex(bytes);
    for e in expected {
        if e.hex != actual {
            return Err(format!(
                "{name} does not match the SHA-256 in {}: expected {}, downloaded {actual}. \
                 It was not saved.",
                e.source, e.hex
            ));
        }
    }
    Ok(expected.iter().map(|e| e.source).collect())
}

/// Compare two versions the way releases are actually numbered.
///
/// Deliberately not a string comparison: `0.10.0` is newer than `0.9.0` and
/// sorts before it alphabetically, which is exactly the bug that makes an
/// updater stop offering updates at version 10.
fn is_newer(latest: &str, current: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        v.trim_start_matches(['v', 'V'])
            // A pre-release suffix is ignored for ordering rather than guessed at.
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    }
    let (a, b) = (parts(latest), parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// Whether this build can download and run its own installer.
///
/// Only the Windows installer can. On Android an update is an APK, and Android
/// installs one only through its own prompt, from the release page.
const SELF_INSTALL: bool = cfg!(windows);

const NOT_HERE: &str =
    "this app cannot install updates itself on this platform; install the new version from the release page";

/// The Windows installer among a release's assets.
fn installer(assets: &[Asset]) -> Option<Asset> {
    assets
        .iter()
        .find(|a| a.name.ends_with("-setup.exe"))
        .or_else(|| assets.iter().find(|a| a.name.ends_with(".msi")))
        .cloned()
}

fn host_allowed(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else { return false };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || url.contains('\\')
    {
        return false;
    }
    let Some(host) = parsed.host_str() else { return false };
    // On `github.com` the host alone is not enough. Anyone can publish a
    // release on github.com, so a bare host check there would accept an
    // installer from any repository on the site. The path has to be this
    // project's own releases — which costs nothing, because that is the only
    // shape GitHub ever produces for our assets.
    if host == "github.com" {
        return parsed.path().starts_with(&format!("/{REPO}/releases/download/"));
    }
    ALLOWED_HOSTS.contains(&host)
}

fn update_key(pin: Option<&str>) -> Result<[u8; 32], String> {
    let hex =
        pin.filter(|s| is_sha256_hex(s)).ok_or("no valid update signing key in this build")?;
    let mut key = [0; 32];
    for (byte, pair) in key.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    }
    Ok(key)
}

const PIN: Option<&str> = option_env!("WTFAULT_UPDATE_PUBLIC_KEY");

fn signature_asset<'a>(assets: &'a [Asset], name: &str) -> Result<&'a Asset, String> {
    let file = format!("{name}.sig");
    let mut matches = assets.iter().filter(|a| a.name == file);
    let asset = matches.next().ok_or("missing installer signature")?;
    if matches.next().is_some() || asset.size != 64 || !host_allowed(&asset.browser_download_url) {
        return Err("invalid installer signature asset".into());
    }
    Ok(asset)
}

// Keep the format in sync with scripts/sign-update.mjs.
fn authenticate(
    key: &[u8; 32],
    tag: &str,
    name: &str,
    digest: &str,
    signature: &[u8],
) -> Result<(), String> {
    let message = format!("wtfault-update-v1\n{tag}\n{name}\n{digest}\n");
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(message.as_bytes(), signature)
        .map_err(|_| "installer signature verification failed".into())
}

fn redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() < 5 && host_allowed(attempt.url().as_str()) {
            attempt.follow()
        } else {
            attempt.error("unexpected update redirect")
        }
    })
}

/// Ask GitHub whether there is a newer release.
///
/// Never returns `Err`: a failed check is a status with a reason in it, because
/// "we could not reach GitHub" is something to show a person calmly rather than
/// an error that colours the whole screen red.
pub async fn check() -> UpdateStatus {
    let client = match reqwest::Client::builder()
        .redirect(redirects())
        .timeout(Duration::from_secs(15))
        .user_agent(format!("wtfault-scanner/{}", current_version()))
        .build()
    {
        Ok(c) => c,
        Err(e) => return UpdateStatus::failed(format!("could not build an HTTP client: {e}")),
    };

    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let response = match client.get(&url).send().await {
        Ok(r) => r,
        Err(e) => return UpdateStatus::failed(format!("could not reach GitHub: {e}")),
    };

    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return UpdateStatus::failed(
            "GitHub returned 404 for the releases endpoint. That is what a private repository \
             looks like to an unauthenticated request: the releases have to be public for the \
             app to see them.",
        );
    }
    if !response.status().is_success() {
        return UpdateStatus::failed(format!("GitHub answered {}", response.status()));
    }

    let release: Release = match response.json().await {
        Ok(r) => r,
        Err(e) => return UpdateStatus::failed(format!("could not read the release: {e}")),
    };

    // A phone cannot run a Windows installer, and Android only installs an
    // APK through its own prompt. Say that a newer version exists and where it
    // is, and never offer the install button that could not work.
    if !SELF_INSTALL {
        let newer = is_newer(&release.tag_name, current_version());
        return UpdateStatus {
            current: current_version().to_string(),
            update_available: false,
            latest: Some(release.tag_name.clone()),
            notes: release.body.clone(),
            url: release.html_url.clone(),
            size: None,
            error: newer.then(|| {
                format!(
                    "{} is out. This app cannot install it itself here: open the release page to update.",
                    release.tag_name
                )
            }),
        };
    }

    let asset = installer(&release.assets);
    let newer = is_newer(&release.tag_name, current_version());
    let error = if newer {
        asset
            .as_ref()
            .ok_or_else(|| "no Windows installer attached".to_string())
            .and_then(|a| signature_asset(&release.assets, &a.name))
            .and_then(|_| update_key(PIN))
            .err()
    } else {
        None
    };
    UpdateStatus {
        current: current_version().to_string(),
        update_available: newer && error.is_none(),
        latest: Some(release.tag_name.clone()),
        notes: release.body.clone(),
        url: release.html_url.clone(),
        size: asset.as_ref().map(|a| a.size),
        error,
    }
}

/// Download the newest installer and start it.
///
/// Returns the path it was written to. The installer runs as a separate
/// process: this app cannot replace its own running binary, so it hands over
/// and exits rather than pretending to update itself in place.
/// How far along a background download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Nothing has been asked for.
    Idle,
    /// Fetching the installer.
    Downloading,
    /// On disk, size, digests and signature checked, awaiting approval.
    Ready,
    /// It did not finish. `error` says why.
    Failed,
}

/// The background download, as the interface sees it.
#[derive(Debug, Clone, Serialize)]
pub struct DownloadState {
    /// What it is doing.
    pub stage: Stage,
    /// Which version is being fetched.
    pub version: Option<String>,
    /// Bytes on disk so far.
    pub downloaded: u64,
    /// What the release says the installer weighs, when it said.
    pub total: Option<u64>,
    /// Where it landed, once it is `Ready`.
    pub path: Option<String>,
    /// What its SHA-256 was checked against, once it is `Ready`.
    pub verified_against: Vec<String>,
    // Populated only after authentication. Never accepted from the client.
    #[serde(skip)]
    signed_digest: Option<String>,
    /// Why it stopped, when it stopped badly.
    pub error: Option<String>,
}

impl Default for DownloadState {
    fn default() -> Self {
        DownloadState {
            stage: Stage::Idle,
            version: None,
            downloaded: 0,
            total: None,
            path: None,
            verified_against: Vec::new(),
            signed_digest: None,
            error: None,
        }
    }
}

static DOWNLOAD: std::sync::Mutex<Option<DownloadState>> = std::sync::Mutex::new(None);

/// Where the download has got to.
pub fn download_state() -> DownloadState {
    DOWNLOAD.lock().ok().and_then(|s| s.clone()).unwrap_or_default()
}

fn set_state(state: DownloadState) {
    if let Ok(mut slot) = DOWNLOAD.lock() {
        *slot = Some(state);
    }
}

/// Fetch the installer in the background, without installing it.
///
/// Separate from installing on purpose. Waiting for a download after pressing a
/// button is the part of an update that feels like being interrupted; the bytes
/// can be on disk long before anyone decides they want them, and then the
/// decision costs a restart instead of a wait.
///
/// Idempotent: asking again while one is running, or after one has finished,
/// does nothing.
pub async fn download() -> DownloadState {
    if !SELF_INSTALL {
        return DownloadState {
            stage: Stage::Failed,
            error: Some(NOT_HERE.into()),
            ..Default::default()
        };
    }
    {
        let current = download_state();
        if matches!(current.stage, Stage::Downloading | Stage::Ready) {
            return current;
        }
    }

    set_state(DownloadState { stage: Stage::Downloading, ..Default::default() });

    match fetch_installer().await {
        Ok(state) => state,
        Err(e) => {
            let failed =
                DownloadState { stage: Stage::Failed, error: Some(e), ..Default::default() };
            set_state(failed.clone());
            failed
        }
    }
}

async fn fetch_installer() -> Result<DownloadState, String> {
    let client = reqwest::Client::builder()
        .redirect(redirects())
        .timeout(Duration::from_secs(600))
        .user_agent(format!("wtfault-scanner/{}", current_version()))
        .build()
        .map_err(|e| e.to_string())?;

    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let release: Release = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("could not reach GitHub: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub refused the request: {e}"))?
        .json()
        .await
        .map_err(|e| format!("could not read the release: {e}"))?;

    if !is_newer(&release.tag_name, current_version()) {
        return Err(format!(
            "the newest release is {} and this build is {}, so there is nothing to install",
            release.tag_name,
            current_version()
        ));
    }

    let asset = installer(&release.assets)
        .ok_or_else(|| String::from("that release has no Windows installer attached"))?;

    // The download URL comes from GitHub's own response, but it is still
    // checked: this is the one place in the app that writes an executable and
    // runs it, and "the server told us to" is not a reason to skip looking.
    if !host_allowed(&asset.browser_download_url) {
        return Err(format!(
            "the installer is hosted at an unexpected address ({}), so it was not downloaded",
            asset.browser_download_url
        ));
    }

    let key = update_key(PIN)?;
    let sig = signature_asset(&release.assets, &asset.name)?;
    let mut response = client
        .get(&sig.browser_download_url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    let mut signature = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if signature.len() + chunk.len() > 64 {
            return Err("oversized signature".into());
        }
        signature.extend_from_slice(&chunk);
    }
    if asset.size == 0 || asset.size > 512 * 1024 * 1024 {
        return Err("invalid installer size".into());
    }
    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("could not download the installer: {e}"))?
        .error_for_status()
        .map_err(|e| format!("the download was refused: {e}"))?;

    let mut bytes: Vec<u8> = Vec::with_capacity(asset.size as usize);
    // Read it in pieces rather than in one call, so the interface can say how
    // far along it is. A progress bar that only knows "started" and "finished"
    // is a spinner wearing a costume.
    while let Some(chunk) =
        response.chunk().await.map_err(|e| format!("the download did not complete: {e}"))?
    {
        if (bytes.len() + chunk.len()) as u64 > asset.size {
            return Err("oversized installer".into());
        }
        bytes.extend_from_slice(&chunk);
        set_state(DownloadState {
            stage: Stage::Downloading,
            version: Some(release.tag_name.clone()),
            downloaded: bytes.len() as u64,
            total: Some(asset.size),
            path: None,
            verified_against: Vec::new(),
            signed_digest: None,
            error: None,
        });
    }

    if bytes.len() as u64 != asset.size {
        return Err(format!(
            "the installer downloaded as {} bytes but the release says it is {}. It was not run.",
            bytes.len(),
            asset.size
        ));
    }

    let mut expected = Vec::new();
    if let Some(hex) = api_digest(&asset) {
        expected.push(Expected { source: "GitHub's record of the asset", hex });
    }
    if let Some(hex) = checksums(&client, &release.assets)
        .await?
        .and_then(|sums| listed_digest(&sums, &asset.name))
    {
        expected.push(Expected { source: CHECKSUMS, hex });
    }
    let verified = verify(&bytes, &asset.name, &expected)?;

    let digest = sha256_hex(&bytes);
    authenticate(&key, &release.tag_name, &asset.name, &digest, &signature)?;

    // Never use remote metadata as a filesystem path.
    use ring::rand::SecureRandom;
    use std::io::Write;
    let mut nonce = [0u8; 16];
    ring::rand::SystemRandom::new().fill(&mut nonce).map_err(|e| e.to_string())?;
    let dir = std::env::temp_dir().join(format!("wtfault-{:032x}", u128::from_le_bytes(nonce)));
    if !dir.is_absolute() {
        return Err("invalid temporary directory".into());
    }
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(if asset.name.ends_with(".msi") { "setup.msi" } else { "setup.exe" });
    std::fs::File::create_new(&path)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|e| format!("could not save the installer: {e}"))?;

    tracing::info!(version = %release.tag_name, path = %path.display(), "an update is downloaded and ready to install");

    let ready = DownloadState {
        stage: Stage::Ready,
        version: Some(release.tag_name),
        downloaded: bytes.len() as u64,
        total: Some(asset.size),
        path: Some(path.to_str().ok_or("invalid installer path")?.to_owned()),
        signed_digest: Some(digest),
        verified_against: verified.into_iter().map(String::from).collect(),
        error: None,
    };
    set_state(ready.clone());
    Ok(ready)
}

/// The release's checksums file, when it has one. Fetched under the same host
/// rule as the installer; a file that is there but cannot be read is an
/// error rather than a reason to skip the check.
async fn checksums(client: &reqwest::Client, assets: &[Asset]) -> Result<Option<String>, String> {
    let Some(asset) = assets.iter().find(|a| a.name == CHECKSUMS) else {
        return Ok(None);
    };
    if !host_allowed(&asset.browser_download_url) {
        return Err(format!(
            "{CHECKSUMS} is hosted at an unexpected address ({}), so the installer was not saved",
            asset.browser_download_url
        ));
    }
    let text = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("could not download {CHECKSUMS}: {e}"))?
        .error_for_status()
        .map_err(|e| format!("the download of {CHECKSUMS} was refused: {e}"))?
        .text()
        .await
        .map_err(|e| format!("could not read {CHECKSUMS}: {e}"))?;
    Ok(Some(text))
}

/// Flags that make the installer do its work without ever drawing a window.
///
/// All three are the generated NSIS script's own, and none of them is a trick:
///
///   `/S`      silent — no pages, no wizard, no finish screen;
///   `/UPDATE` update mode, which is passed through to the *uninstaller* so the
///             previous version is removed as quietly as this one is installed;
///   `/R`      relaunch the application afterwards, which the script honours
///             only in silent and passive modes.
///
/// In silent mode the script also finds the running application and closes it
/// itself rather than asking, which is what makes this safe to start from
/// inside the application being replaced.
const SILENT_INSTALL_ARGS: [&str; 3] = ["/S", "/UPDATE", "/R"];

// Hold the file open without write or delete sharing until CreateProcess returns.
fn checked_file(
    path: &std::path::Path,
    size: u64,
    digest: Option<&str>,
) -> Result<std::fs::File, String> {
    use std::io::Read;
    let digest = digest.ok_or("missing authenticated installer digest")?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    let mut file = options.open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    (&mut file).take(size + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 != size || sha256_hex(&bytes) != digest {
        return Err("installer changed after signature verification".into());
    }
    Ok(file)
}

/// Install what has been downloaded, and get out of the way.
///
/// Downloads first if nobody has already, so this is still one call for anyone
/// who wants the old behaviour.
pub async fn apply() -> Result<String, String> {
    if !SELF_INSTALL {
        return Err(NOT_HERE.into());
    }
    let state = match download_state().stage {
        Stage::Ready => download_state(),
        _ => download().await,
    };

    let path = match (state.stage, state.path) {
        (Stage::Ready, Some(p)) => p,
        (_, _) => {
            return Err(state
                .error
                .unwrap_or_else(|| String::from("the installer has not been downloaded")))
        }
    };

    let _guard = checked_file(path.as_ref(), state.downloaded, state.signed_digest.as_deref())
        .inspect_err(|error| {
            set_state(DownloadState {
                stage: Stage::Failed,
                error: Some(error.clone()),
                ..Default::default()
            })
        })?;
    let mut command = if path.ends_with(".msi") {
        let root = crate::support::windows_root()?;
        let mut cmd = std::process::Command::new(root.join("System32/msiexec.exe"));
        cmd.arg("/i").arg(&path);
        cmd
    } else {
        let mut cmd = std::process::Command::new(&path);
        cmd.args(SILENT_INSTALL_ARGS);
        cmd
    };

    // Before the installer starts, not after.
    //
    // In silent mode the installer closes this application itself, and it does
    // not wait to be asked. Anything this process planned to do on the way out
    // may simply not happen, so the one thing that must happen — saying that
    // this exit was deliberate — happens first. Otherwise every silent update
    // would be reported as a crash on the next launch, which is how a warning
    // that matters gets trained out of somebody.
    crate::support::end_run();

    command.spawn().map_err(|e| format!("could not start the installer: {e}"))?;

    tracing::info!(installer = %path, "handing over to the installer");

    // Leave anyway rather than waiting to be closed. The installer would get
    // there, but a window that lingers for a second looking unresponsive while
    // something else decides to kill it is a worse thing to watch than one that
    // closes when it said it would.
    tokio::spawn(async {
        tokio::time::sleep(QUIT_DELAY).await;
        std::process::exit(0);
    });

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_signer_interoperates_with_the_updater() {
        // Generated by scripts/sign-update.mjs with a disposable key.
        let key =
            update_key(Some("3dfe030ee0ce58135ea828dce895ef759e939b5f5ccc4b5ad72c57e770aa2350"))
                .unwrap();
        let sig = [
            update_key(Some("3a3b5dca547ae6bebf5b2e43c25d6750081b412ef94f86532913a627bc4aa18e"))
                .unwrap(),
            update_key(Some("a60c5829c17a0f9e435e0dbb92618fc29ce6fb4c9e7a8e8055c68db56d0fc007"))
                .unwrap(),
        ]
        .concat();
        authenticate(&key, "v0.6.0", SETUP, &sha256_hex(b"installer"), &sig).unwrap();
    }

    #[test]
    fn signature_binds_bytes_version_and_name() {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let pair = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
        let key = pair.public_key().as_ref().try_into().unwrap();
        let hash = sha256_hex(b"installer");
        let sig = pair.sign(format!("wtfault-update-v1\nv1\n{SETUP}\n{hash}\n").as_bytes());
        let check = |tag: &str, name: &str, digest: &str, signature: &[u8]| {
            authenticate(&key, tag, name, digest, signature)
        };
        check("v1", SETUP, &hash, sig.as_ref()).unwrap();
        assert!(check("v2", SETUP, &hash, sig.as_ref()).is_err());
        assert!(check("v1", "other.msi", &hash, sig.as_ref()).is_err());
        assert!(check("v1", SETUP, &sha256_hex(b"changed"), sig.as_ref()).is_err());
        assert!(check("v1", SETUP, &hash, &[]).is_err());
        assert!(check("v1", SETUP, &hash, &[0; 64]).is_err());
        assert!(signature_asset(&[], SETUP).is_err());
        assert!(update_key(None).is_err());
        assert!(update_key(Some("bad")).is_err());
        assert_eq!(update_key(Some(&"ab".repeat(32))).unwrap(), [0xab; 32]);
    }

    #[test]
    fn only_one_exact_signature_asset_is_accepted() {
        let mut sig = Asset {
            name: format!("{SETUP}.sig"),
            browser_download_url: format!(
                "https://github.com/{REPO}/releases/download/v1/{SETUP}.sig"
            ),
            size: 64,
            digest: None,
        };
        assert!(signature_asset(std::slice::from_ref(&sig), SETUP).is_ok());
        assert!(signature_asset(&[sig.clone(), sig.clone()], SETUP).is_err());
        sig.size = 65;
        assert!(signature_asset(std::slice::from_ref(&sig), SETUP).is_err());
        sig.size = 64;
        sig.browser_download_url = "https://example.com/installer.sig".into();
        assert!(signature_asset(&[sig], SETUP).is_err());
    }

    #[test]
    fn launch_requires_unchanged_authenticated_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup.exe");
        std::fs::write(&path, b"good").unwrap();
        let digest = sha256_hex(b"good");
        assert!(checked_file(&path, 4, None).is_err());
        let guard = checked_file(&path, 4, Some(&digest)).unwrap();
        #[cfg(windows)]
        assert!(std::fs::write(&path, b"evil").is_err());
        drop(guard);
        std::fs::write(&path, b"evil").unwrap();
        assert!(checked_file(&path, 4, Some(&digest)).is_err());
    }

    /// The bug every hand-rolled updater has: string comparison stops offering
    /// updates the moment a version number reaches double digits.
    #[test]
    fn version_ordering_is_numeric_not_alphabetical() {
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        // A shorter version is not automatically older.
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(is_newer("1.0.1", "1.0"));
    }

    #[test]
    fn a_prerelease_suffix_does_not_break_the_comparison() {
        assert!(is_newer("0.2.0-beta1", "0.1.0"));
        assert!(!is_newer("0.1.0-beta1", "0.1.0"));
    }

    #[test]
    fn only_github_hosts_are_accepted() {
        assert!(host_allowed("https://objects.githubusercontent.com/x"));
        assert!(host_allowed("https://release-assets.githubusercontent.com/y"));
        assert!(!host_allowed("https://example.com/evil.exe"));
        assert!(!host_allowed("https://evil.example\\a.githubusercontent.com/x"));
        assert!(!host_allowed("https://user@objects.githubusercontent.com/x"));
        assert!(!host_allowed(&format!("https://github.com/{REPO}/releases/download/../../other")));
        assert!(!host_allowed("http://objects.githubusercontent.com/x"));
        assert!(!host_allowed("https://githubusercontent.com.evil.com/x"));
    }

    /// The URL GitHub actually puts in `browser_download_url`.
    ///
    /// This is the one the allowlist rejected. Every test above used a CDN
    /// host, which is where a download *ends up* after the redirect — and none
    /// used the `github.com` address every asset actually starts from, so the
    /// suite was green while no update could ever install. Built from `REPO`
    /// rather than pasted, so it cannot drift away from the real thing.
    #[test]
    fn the_url_github_really_publishes_is_accepted() {
        let real = format!(
            "https://github.com/{REPO}/releases/download/v0.3.2/WTFault.Scanner_0.3.2_x64-setup.exe"
        );
        assert!(host_allowed(&real), "the updater must accept its own installer: {real}");
    }

    /// And `github.com` is not a blank cheque. Anyone can publish a release
    /// there, so the host alone would accept an installer from any repository
    /// on the site.
    #[test]
    fn another_projects_release_on_github_is_still_refused() {
        assert!(!host_allowed(
            "https://github.com/someone-else/malware/releases/download/v1/setup.exe"
        ));
        // Including one that merely starts with our owner's name.
        assert!(!host_allowed(
            "https://github.com/christianOrona-evil/x/releases/download/v1/setup.exe"
        ));
        // And a path that reaches our repo's name from the wrong place.
        assert!(!host_allowed("https://github.com/evil/wtfault-scanner-setup.exe"));
    }

    #[test]
    fn the_windows_installer_is_preferred_over_the_msi() {
        let assets = vec![
            Asset {
                name: "app.msi".into(),
                browser_download_url: "https://objects.githubusercontent.com/m".into(),
                size: 2,
                digest: None,
            },
            Asset {
                name: "app-setup.exe".into(),
                browser_download_url: "https://objects.githubusercontent.com/e".into(),
                size: 1,
                digest: None,
            },
        ];
        assert_eq!(installer(&assets).unwrap().name, "app-setup.exe");
    }

    #[test]
    fn a_release_with_no_installer_offers_nothing() {
        let assets = vec![Asset {
            name: "notes.txt".into(),
            browser_download_url: "https://objects.githubusercontent.com/n".into(),
            size: 1,
            digest: None,
        }];
        assert!(installer(&assets).is_none());
    }

    const SETUP: &str = "WTFault.Scanner_0.6.0_x64-setup.exe";

    fn expected(source: &'static str, bytes: &[u8]) -> Expected {
        Expected { source, hex: sha256_hex(bytes) }
    }

    /// The known answer, so the hash is SHA-256 and not merely consistent.
    #[test]
    fn the_hash_is_sha256() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// The listing `sha256sum` writes, as the release workflow writes it.
    #[test]
    fn the_installer_line_is_found_in_a_checksums_listing() {
        let hex = sha256_hex(b"installer");
        let sums = format!(
            "{}  WTFault.Scanner_0.6.0_x64_en-US.msi\n{hex}  {SETUP}\n{}  app.apk\n",
            sha256_hex(b"msi"),
            sha256_hex(b"apk")
        );
        assert_eq!(listed_digest(&sums, SETUP), Some(hex.clone()));
        // Binary mode, Windows line endings, upper case: the same file.
        let windows = format!("{} *{SETUP}\r\n", hex.to_uppercase());
        assert_eq!(listed_digest(&windows, SETUP), Some(hex));
        // A name that only starts the same is another file.
        assert_eq!(listed_digest(&sums, "WTFault.Scanner_0.6.0_x64-setup"), None);
        assert_eq!(listed_digest("not a listing", SETUP), None);
    }

    #[test]
    fn a_github_digest_is_read_only_when_it_is_a_sha256() {
        let mut asset = Asset {
            name: SETUP.into(),
            browser_download_url: "https://github.com/x".into(),
            size: 1,
            digest: Some(format!("sha256:{}", sha256_hex(b"x").to_uppercase())),
        };
        assert_eq!(api_digest(&asset), Some(sha256_hex(b"x")));
        asset.digest = Some("md5:0cc175b9c0f1b6a831c399e269772661".into());
        assert_eq!(api_digest(&asset), None);
        asset.digest = None;
        assert_eq!(api_digest(&asset), None);
    }

    #[test]
    fn an_installer_that_matches_every_stated_digest_is_kept() {
        let bytes = b"the installer";
        let stated = [expected("GitHub", bytes), expected(CHECKSUMS, bytes)];
        assert_eq!(verify(bytes, SETUP, &stated).unwrap(), vec!["GitHub", CHECKSUMS]);
    }

    /// One digest matching is not enough when another disagrees: the two are
    /// meant to be the same file's, so a disagreement means something changed.
    #[test]
    fn an_installer_that_differs_from_any_stated_digest_is_refused() {
        let bytes = b"the installer";
        let stated = [expected("GitHub", bytes), expected(CHECKSUMS, b"another installer")];
        let why = verify(bytes, SETUP, &stated).unwrap_err();
        assert!(why.contains(CHECKSUMS) && why.contains("was not saved"), "{why}");
    }

    #[test]
    fn an_installer_nobody_vouched_for_is_refused() {
        let why = verify(b"the installer", SETUP, &[]).unwrap_err();
        assert!(why.contains("states no SHA-256"), "{why}");
    }
}

#[cfg(test)]
mod release_ordering {
    use super::*;

    /// The case that shipped broken: a published `v0.3.0` sitting next to an
    /// installed `0.2.0`. The comparison was never the problem - nothing in the
    /// interface asked - but a release tag carries a `v` and the version does
    /// not, so this is worth holding still.
    #[test]
    fn a_v_prefixed_tag_is_newer_than_a_bare_version() {
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("0.3.0", "0.2.0"));
        assert!(!is_newer("v0.3.0", "0.3.0"));
        assert!(!is_newer("v0.2.0", "0.3.0"));
    }

    /// Uneven lengths must not read as newer. `0.3` and `0.3.0` are the same
    /// release, and offering somebody an update to what they are running is a
    /// good way to make them stop trusting the prompt.
    #[test]
    fn a_shorter_version_string_is_not_newer() {
        assert!(!is_newer("0.3", "0.3.0"));
        assert!(!is_newer("0.3.0", "0.3"));
        assert!(is_newer("0.3.1", "0.3"));
    }

    /// A pre-release suffix is ignored for ordering rather than guessed at.
    #[test]
    fn a_pre_release_suffix_does_not_confuse_the_comparison() {
        assert!(is_newer("v0.4.0-rc1", "0.3.0"));
        assert!(!is_newer("v0.3.0-rc1", "0.3.0"));
    }
    /// The version this binary reports and the version its installer carries
    /// must be the same number.
    ///
    /// If they drift, the updater loops. It compares the published tag against
    /// `CARGO_PKG_VERSION`, so an installer stamped 0.3.2 that installs a
    /// binary reporting 0.3.1 will offer the same update, install it, and find
    /// itself still out of date — forever, with no error anywhere, because
    /// every individual step worked.
    ///
    /// Read from the manifest rather than hardcoded: a test that repeated the
    /// number would be a fifth place to update and would pass while the other
    /// four disagreed.
    #[test]
    fn the_reported_version_matches_the_installer_version() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let conf = manifest.join("../desktop/src-tauri/tauri.conf.json");
        let text = std::fs::read_to_string(&conf)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", conf.display()));
        let parsed: serde_json::Value =
            serde_json::from_str(&text).expect("tauri.conf.json is valid json");
        let bundled = parsed["version"].as_str().expect("tauri.conf.json states a version");

        assert_eq!(
            bundled,
            env!("CARGO_PKG_VERSION"),
            "the installer would carry {bundled} while the app reports {}, and the updater \
             would offer the same update forever",
            env!("CARGO_PKG_VERSION")
        );
    }
}
