//! Parts of this database, as files another device can import.
//!
//! A sync moves two kinds of thing: what is known about each vehicle, which is
//! small and changes often, and recordings, which are large and never change
//! once a session has ended. Each goes in a file of its own, and each file is
//! an ordinary database holding only that part, so bringing one in is
//! [`crate::import`] and nothing new.

use crate::import::CARRIED;
use crate::schema;
use crate::store::{storage, SessionStore};
use aim_types::{AimError, AimResult, ErrorCode};
use rusqlite::{params, types::ValueRef, Connection};
use std::path::Path;

/// What is not a recording. In an order that satisfies the foreign keys.
const KNOWLEDGE: &[&str] = &[
    "vehicles",
    "knowledge_facts",
    "knowledge_sightings",
    "knowledge_decisions",
    "devices",
    "vehicle_merges",
    "forgotten",
    "as_built",
    "vpic_replies",
    "dashboard_layouts",
    "checkups",
    "online_replies",
    "chats",
    "chat_turns",
];

/// A recording, and what hangs off it. In an order that satisfies the foreign
/// keys: events before what points at them.
const RECORDING: &[&str] = &[
    "connections",
    "modules",
    "session_events",
    "dtcs",
    "measurements",
    "test_runs",
    "agent_traces",
    "diagnoses",
    "config_captures",
];

/// A session that could be shared, and how much is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareableSession {
    /// The session.
    pub id: String,
    /// The number of its last event, which is how many it has.
    pub events: i64,
}

/// A file of the sync folder this device has dealt with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandledFile {
    /// Its name.
    pub name: String,
    /// Which version of it.
    pub revision: String,
    /// Why it was not taken in. `None` when it was.
    pub problem: Option<String>,
}

fn columns(table: &str) -> String {
    CARRIED.iter().find(|(t, _)| *t == table).map(|(_, c)| c.join(", ")).unwrap_or_default()
}

/// Make an empty database at `path`, for a part of this one to be copied into.
fn empty_at(path: &Path) -> AimResult<String> {
    let target = path.to_str().ok_or_else(|| {
        AimError::new(ErrorCode::StorageError, format!("{} is not a UTF-8 path", path.display()))
    })?;
    if path.exists() {
        return Err(AimError::new(
            ErrorCode::StorageError,
            format!("{} is already there", path.display()),
        ));
    }
    let mut fresh = Connection::open(path).map_err(storage)?;
    schema::migrate(&mut fresh)?;
    Ok(target.to_string())
}

impl SessionStore {
    /// Run `copy` with the database at `target` attached as `part`.
    fn with_part(
        &self,
        target: &str,
        copy: impl FnOnce(&Connection) -> AimResult<()>,
    ) -> AimResult<()> {
        let conn = self.lock()?;
        conn.execute("ATTACH DATABASE ?1 AS part", [target]).map_err(storage)?;
        let done = (|| {
            let tx = conn.unchecked_transaction().map_err(storage)?;
            copy(&tx)?;
            tx.commit().map_err(storage)
        })();
        let _ = conn.execute_batch("DETACH DATABASE part");
        done
    }

    /// Write everything known that is not a recording to a new file at `path`.
    pub fn export_knowledge(&self, path: impl AsRef<Path>) -> AimResult<()> {
        let target = empty_at(path.as_ref())?;
        self.with_part(&target, |conn| {
            for table in KNOWLEDGE {
                let c = columns(table);
                conn.execute(
                    &format!("INSERT INTO part.{table} ({c}) SELECT {c} FROM main.{table}"),
                    [],
                )
                .map_err(storage)?;
            }
            Ok(())
        })
    }

    /// Write one session and everything recorded in it to a new file at `path`.
    pub fn export_session(&self, id: &str, path: impl AsRef<Path>) -> AimResult<()> {
        let target = empty_at(path.as_ref())?;
        self.with_part(&target, |conn| {
            let c = columns("vehicles");
            conn.execute(
                &format!(
                    "INSERT INTO part.vehicles ({c}) SELECT {c} FROM main.vehicles
                     WHERE id = (SELECT vehicle_id FROM main.sessions WHERE id = ?1)"
                ),
                [id],
            )
            .map_err(storage)?;
            let c = columns("sessions");
            let found = conn
                .execute(
                    &format!(
                        "INSERT INTO part.sessions ({c}) SELECT {c} FROM main.sessions
                         WHERE id = ?1"
                    ),
                    [id],
                )
                .map_err(storage)?;
            if found == 0 {
                return Err(AimError::not_found(format!("no session {id}")));
            }
            for table in RECORDING {
                let c = columns(table);
                conn.execute(
                    &format!(
                        "INSERT INTO part.{table} ({c}) SELECT {c} FROM main.{table}
                         WHERE session_id = ?1"
                    ),
                    [id],
                )
                .map_err(storage)?;
            }
            Ok(())
        })
    }

    /// Every session with something recorded in it, oldest first.
    pub fn shareable_sessions(&self) -> AimResult<Vec<ShareableSession>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT s.id, MAX(e.seq) FROM sessions s
                 JOIN session_events e ON e.session_id = s.id
                 GROUP BY s.id ORDER BY s.started_at, s.id",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([], |r| Ok(ShareableSession { id: r.get(0)?, events: r.get(1)? }))
            .map_err(storage)?;
        rows.collect::<Result<_, _>>().map_err(storage)
    }

    /// A digest of everything [`SessionStore::export_knowledge`] would write.
    ///
    /// The same content gives the same digest, so an unchanged device has
    /// nothing to send. The file itself will not do: it carries when it was
    /// made.
    pub fn knowledge_fingerprint(&self) -> AimResult<String> {
        let conn = self.lock()?;
        let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
        for table in KNOWLEDGE {
            let c = columns(table);
            let n = c.split(", ").count();
            let order = (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
            ctx.update(table.as_bytes());
            let mut stmt = conn
                .prepare(&format!("SELECT {c} FROM {table} ORDER BY {order}"))
                .map_err(storage)?;
            let mut rows = stmt.query([]).map_err(storage)?;
            while let Some(r) = rows.next().map_err(storage)? {
                for i in 0..n {
                    // A tag and a length, so that two different rows never
                    // read as the same run of bytes.
                    let (tag, bytes) = match r.get_ref(i).map_err(storage)? {
                        ValueRef::Null => (0u8, Vec::new()),
                        ValueRef::Integer(v) => (1, v.to_be_bytes().to_vec()),
                        ValueRef::Real(v) => (2, v.to_be_bytes().to_vec()),
                        ValueRef::Text(v) => (3, v.to_vec()),
                        ValueRef::Blob(v) => (4, v.to_vec()),
                    };
                    ctx.update(&[tag]);
                    ctx.update(&(bytes.len() as u64).to_be_bytes());
                    ctx.update(&bytes);
                }
            }
        }
        Ok(aim_types::hex(ctx.finish().as_ref()))
    }

    /// The files of the sync folder this device has dealt with.
    pub fn handled_files(&self) -> AimResult<Vec<HandledFile>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT name, revision, problem FROM sync_files ORDER BY name")
            .map_err(storage)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(HandledFile { name: r.get(0)?, revision: r.get(1)?, problem: r.get(2)? })
            })
            .map_err(storage)?;
        rows.collect::<Result<_, _>>().map_err(storage)
    }

    /// Note that a file was taken in, or why it could not be.
    pub fn note_handled(&self, file: &HandledFile) -> AimResult<()> {
        self.lock()?
            .execute(
                "INSERT INTO sync_files (name, revision, problem, handled_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(name) DO UPDATE SET
                     revision = excluded.revision, problem = excluded.problem,
                     handled_at = excluded.handled_at",
                params![file.name, file.revision, file.problem, aim_types::now().to_rfc3339()],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Forget which files were dealt with, for a different account or a fresh
    /// start. The next sync looks at all of them again, and adds nothing twice.
    pub fn forget_handled_files(&self) -> AimResult<()> {
        self.lock()?.execute("DELETE FROM sync_files", []).map_err(storage)?;
        Ok(())
    }
}
