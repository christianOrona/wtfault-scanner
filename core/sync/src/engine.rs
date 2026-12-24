//! What one sync does.
//!
//! The folder holds two kinds of file, both compressed WTFault databases:
//!
//! - `knowledge-<device>.sqlite.gz` — everything one device knows that is not
//!   a recording. Only that device ever writes it, so two devices syncing at
//!   the same moment cannot overwrite each other.
//! - `session-<id>-<events>.sqlite.gz` — one recorded session. How much is in
//!   it is part of the name, so one that was finished later is a new file.
//!
//! Each file is taken in whole or not at all, and each stands alone, so a sync
//! cut off half way leaves nothing half done: the next one carries on.
//!
//! What was learned goes first, both ways, because it is small and it is what
//! makes the next visit to a car start further ahead. Recordings follow.

use crate::remote::{Remote, RemoteFile, SyncError};
use aim_session::{HandledFile, SessionStore};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most a file may unpack to. The same ceiling an import by hand has.
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

/// The note on a knowledge file that says what is in it.
const FINGERPRINT: &str = "fingerprint";

/// What to do in one sync, and when to stop.
#[derive(Clone)]
pub struct Options {
    /// A folder for files on their way in or out. Emptied of them afterwards.
    pub work_dir: PathBuf,
    /// The session being recorded right now, which is not finished.
    pub recording: Option<String>,
    /// Whether to move recordings too. Off on a metered connection.
    pub recordings: bool,
    /// Asked between files. True ends the sync there.
    pub stop: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Options {
    /// Everything, with nothing to stop for.
    pub fn all(work_dir: impl Into<PathBuf>) -> Options {
        Options {
            work_dir: work_dir.into(),
            recording: None,
            recordings: true,
            stop: Arc::new(|| false),
        }
    }
}

/// A file that could not be taken in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// Its name.
    pub file: String,
    /// Why, in words a person can act on.
    pub why: String,
}

/// What a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Facts about vehicles that this device did not have.
    pub facts_received: u64,
    /// Decisions about facts, made elsewhere.
    pub decisions_received: u64,
    /// Vehicles this device had never met.
    pub vehicles_received: u64,
    /// Recorded sessions taken in, new or finished.
    pub sessions_received: u64,
    /// Chats with the assistant that this device did not have.
    pub chats_received: u64,
    /// Recorded sessions sent.
    pub sessions_sent: u64,
    /// Whether what this device knows was sent. Not when nothing had changed.
    pub knowledge_sent: bool,
    /// Recordings left for a connection that is not metered.
    pub recordings_waiting: u64,
    /// Files that were left out, and why.
    pub problems: Vec<Problem>,
    /// True when it was told to stop before it was done.
    pub stopped: bool,
}

impl Report {
    /// Whether anything here is different for it.
    pub fn received_anything(&self) -> bool {
        self.facts_received
            + self.decisions_received
            + self.vehicles_received
            + self.sessions_received
            + self.chats_received
            > 0
    }
}

/// What a file in the folder is, from its name.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Knowledge { device: String },
    Session { id: String, events: i64 },
}

/// An id that is safe as part of a file name, on any system.
fn plain(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn kind_of(name: &str) -> Option<Kind> {
    let stem = name.strip_suffix(".sqlite.gz")?;
    if let Some(device) = stem.strip_prefix("knowledge-") {
        return plain(device).then(|| Kind::Knowledge { device: device.into() });
    }
    let (id, events) = stem.strip_prefix("session-")?.rsplit_once('-')?;
    let events = events.parse().ok().filter(|n| *n > 0)?;
    plain(id).then(|| Kind::Session { id: id.into(), events })
}

fn knowledge_name(device: &str) -> String {
    format!("knowledge-{device}.sqlite.gz")
}

fn session_name(id: &str, events: i64) -> String {
    format!("session-{id}-{events}.sqlite.gz")
}

/// Removes a file on its way in or out, and what SQLite puts beside it,
/// however the work with it ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(dir: &Path) -> Result<Scratch, SyncError> {
        std::fs::create_dir_all(dir)
            .map_err(|e| SyncError::Local(format!("cannot use {}: {e}", dir.display())))?;
        // A session id is random, which is all a name here has to be.
        Ok(Scratch(dir.join(format!("sync-{}.sqlite", aim_types::SessionId::new()))))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

fn pack(file: &Path) -> Result<Vec<u8>, SyncError> {
    let local = |e: std::io::Error| SyncError::Local(format!("cannot pack a file to send: {e}"));
    let content = std::fs::read(file).map_err(local)?;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&content).map_err(local)?;
    gz.finish().map_err(local)
}

fn unpack(packed: &[u8], to: &Path) -> Result<(), String> {
    let mut out = std::fs::File::create(to).map_err(|e| format!("cannot be saved: {e}"))?;
    let mut limited = flate2::read::GzDecoder::new(packed).take(MAX_UNPACKED + 1);
    let n = std::io::copy(&mut limited, &mut out).map_err(|_| "is damaged".to_string())?;
    if n > MAX_UNPACKED {
        return Err("is too large".into());
    }
    Ok(())
}

/// Run work on the database off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, SyncError> + Send + 'static,
) -> Result<T, SyncError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| SyncError::Local(format!("the sync did not finish: {e}")))?
}

struct Run<'a> {
    store: &'a SessionStore,
    remote: &'a dyn Remote,
    options: &'a Options,
    device: String,
    report: Report,
    /// Every file dealt with before, and at which revision.
    handled: BTreeMap<String, HandledFile>,
}

/// Bring this device and the folder up to date with each other.
///
/// The store has to know which device it is. Facts that arrive are merged;
/// reconciling the ones that disagree is for the caller, afterwards.
pub async fn sync_once(
    store: &SessionStore,
    remote: &dyn Remote,
    options: &Options,
) -> Result<Report, SyncError> {
    let device = store.device_id();
    if !plain(&device) {
        return Err(SyncError::Local("this device has no name to sync under".into()));
    }
    let files = remote.list().await?;
    let handled = store.handled_files()?.into_iter().map(|h| (h.name.clone(), h)).collect();
    let mut sync = Run { store, remote, options, device, report: Report::default(), handled };

    let mut knowledge = Vec::new();
    let mut sessions: BTreeMap<String, Vec<(i64, RemoteFile)>> = BTreeMap::new();
    let mut mine = None;
    for file in files {
        match kind_of(&file.name) {
            Some(Kind::Knowledge { device }) if device == sync.device => mine = Some(file),
            Some(Kind::Knowledge { .. }) => knowledge.push(file),
            Some(Kind::Session { id, events }) => {
                sessions.entry(id).or_default().push((events, file))
            }
            // Something a person put there, or a later app's.
            None => {}
        }
    }

    for file in &knowledge {
        if sync.should_stop() {
            return Ok(sync.report);
        }
        sync.take_in(file).await?;
    }
    if sync.should_stop() {
        return Ok(sync.report);
    }
    mine = sync.send_knowledge(mine).await?;
    if sync.send_sessions(&sessions).await? && sync.fetch_sessions(&sessions).await? {
        // A recording can bring a vehicle nobody here had met.
        sync.send_knowledge(mine).await?;
    }
    Ok(sync.report)
}

impl Run<'_> {
    fn should_stop(&mut self) -> bool {
        self.report.stopped |= (self.options.stop)();
        self.report.stopped
    }

    /// The revision as it is remembered. A file this version cannot read is
    /// tried again by a version that might.
    fn revision(&self, file: &RemoteFile) -> String {
        format!("{}@{}", file.revision, aim_session::latest_version())
    }

    /// Whether this exact file was dealt with before. One that could not be
    /// taken in stays in the report, so it is not forgotten about.
    fn dealt_with(&mut self, file: &RemoteFile) -> bool {
        let revision = self.revision(file);
        match self.handled.get(&file.name) {
            Some(h) if h.revision == revision => {
                if let Some(why) = &h.problem {
                    self.report
                        .problems
                        .push(Problem { file: file.name.clone(), why: why.clone() });
                }
                true
            }
            _ => false,
        }
    }

    /// Take in one file. A file that is no good is noted and left; only
    /// trouble with the folder itself ends the sync.
    async fn take_in(&mut self, file: &RemoteFile) -> Result<(), SyncError> {
        if self.dealt_with(file) {
            return Ok(());
        }
        let packed = self.remote.download(file).await?;
        let (store, dir) = (self.store.clone(), self.options.work_dir.clone());
        let taken = blocking(move || {
            let scratch = Scratch::new(&dir)?;
            Ok(unpack(&packed, &scratch.0)
                .and_then(|()| store.import_synced(&scratch.0).map_err(|e| e.message)))
        })
        .await?;
        let problem = match taken {
            Ok(summary) => {
                self.report.facts_received += summary.findings_added;
                self.report.decisions_received += summary.decisions_added;
                self.report.vehicles_received += summary.vehicles_added;
                self.report.chats_received += summary.chats_added;
                self.report.sessions_received += summary.sessions_added + summary.sessions_extended;
                summary.sessions_skipped.first().map(|s| s.reason.clone())
            }
            Err(why) => Some(why),
        };
        if let Some(why) = &problem {
            tracing::warn!(file = %file.name, why, "a synced file was left out");
            self.report.problems.push(Problem { file: file.name.clone(), why: why.clone() });
        }
        let (name, revision) = (file.name.clone(), self.revision(file));
        self.store.note_handled(&HandledFile { name, revision, problem })?;
        Ok(())
    }

    /// Send what this device knows, when it is not what is there already.
    async fn send_knowledge(
        &mut self,
        there: Option<RemoteFile>,
    ) -> Result<Option<RemoteFile>, SyncError> {
        let (store, dir) = (self.store.clone(), self.options.work_dir.clone());
        let already = there.as_ref().and_then(|f| f.notes.get(FINGERPRINT).cloned());
        let packed = blocking(move || {
            let fingerprint = store.knowledge_fingerprint()?;
            if already.as_deref() == Some(fingerprint.as_str()) {
                return Ok(None);
            }
            let scratch = Scratch::new(&dir)?;
            store.export_knowledge(&scratch.0)?;
            Ok(Some((fingerprint, pack(&scratch.0)?)))
        })
        .await?;
        let Some((fingerprint, content)) = packed else { return Ok(there) };
        let notes = BTreeMap::from([(FINGERPRINT.to_string(), fingerprint)]);
        let name = knowledge_name(&self.device);
        let sent = self.remote.upload(&name, &notes, content, there.as_ref()).await?;
        self.report.knowledge_sent = true;
        Ok(Some(sent))
    }

    /// Send every recording the folder has less of. False when told to stop.
    async fn send_sessions(
        &mut self,
        there: &BTreeMap<String, Vec<(i64, RemoteFile)>>,
    ) -> Result<bool, SyncError> {
        for session in self.store.shareable_sessions()? {
            let older = there.get(&session.id).map(Vec::as_slice).unwrap_or_default();
            if older.iter().any(|(n, _)| *n >= session.events)
                || self.options.recording.as_deref() == Some(session.id.as_str())
                || !plain(&session.id)
            {
                continue;
            }
            if !self.options.recordings {
                self.report.recordings_waiting += 1;
                continue;
            }
            if self.should_stop() {
                return Ok(false);
            }
            let (store, dir, id) =
                (self.store.clone(), self.options.work_dir.clone(), session.id.clone());
            let content = blocking(move || {
                let scratch = Scratch::new(&dir)?;
                store.export_session(&id, &scratch.0)?;
                pack(&scratch.0)
            })
            .await?;
            let name = session_name(&session.id, session.events);
            self.remote.upload(&name, &BTreeMap::new(), content, None).await?;
            self.report.sessions_sent += 1;
            // Only once the fuller one is there.
            for (_, file) in older {
                self.remote.discard(file).await?;
            }
        }
        Ok(true)
    }

    /// Take in every recording the folder has more of. False when told to stop.
    async fn fetch_sessions(
        &mut self,
        there: &BTreeMap<String, Vec<(i64, RemoteFile)>>,
    ) -> Result<bool, SyncError> {
        let here: BTreeMap<String, i64> =
            self.store.shareable_sessions()?.into_iter().map(|s| (s.id, s.events)).collect();
        for (id, files) in there {
            let Some((events, file)) = files.iter().max_by_key(|(n, _)| *n) else { continue };
            if here.get(id).is_some_and(|n| n >= events) {
                continue;
            }
            if !self.options.recordings {
                self.report.recordings_waiting += 1;
                continue;
            }
            if self.should_stop() {
                return Ok(false);
            }
            self.take_in(file).await?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_what_a_file_is() {
        assert_eq!(
            kind_of(&session_name("ses_1a2b", 412)),
            Some(Kind::Session { id: "ses_1a2b".into(), events: 412 })
        );
        assert_eq!(
            kind_of(&knowledge_name("dev_9")),
            Some(Kind::Knowledge { device: "dev_9".into() })
        );
        for other in [
            "README.txt",
            "session-ses_1.sqlite.gz",
            "session-ses_1-0.sqlite.gz",
            "session-ses_1--4.sqlite.gz",
            "session-../../x-4.sqlite.gz",
            "knowledge-.sqlite.gz",
            "knowledge-a/b.sqlite.gz",
            "knowledge-dev_9.sqlite",
            "knowledge-dev_9 (1).sqlite.gz",
        ] {
            assert_eq!(kind_of(other), None, "{other}");
        }
    }
}
