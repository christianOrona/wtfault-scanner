//! Schema migrations.
//!
//! Migrations are an ordered, append-only list. Each runs once inside a
//! transaction and is recorded in `schema_migrations`; the applied version is
//! also kept in SQLite's own `user_version` so a database can be identified
//! without reading a table. Editing a shipped migration is forbidden — add a
//! new one — because the garage laptop will be carrying databases from earlier
//! builds.
//!
//! The tables implement handoff §12 plus one addition the handoff calls for in
//! §9: `session_events`, the append-only chronological log that the Diagnostic
//! Flight Recorder replays.

use aim_types::{AimError, AimResult, ErrorCode};
use rusqlite::Connection;

/// One numbered schema step.
pub struct Migration {
    /// Version this migration produces. Strictly increasing, never reused.
    pub version: i64,
    /// What it does, for the migration log and for humans reading `.schema`.
    pub name: &'static str,
    /// The SQL. Runs inside a transaction.
    pub sql: &'static str,
}

/// Every migration, in order. Append only.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial core data model",
        sql: r#"
-- ---------------------------------------------------------------- sessions
-- A session is one connection lifecycle and everything read during it.
CREATE TABLE sessions (
    id           TEXT PRIMARY KEY,
    vehicle_id   TEXT REFERENCES vehicles(id),
    started_at   TEXT NOT NULL,
    ended_at     TEXT,
    label        TEXT
);
CREATE INDEX idx_sessions_started ON sessions(started_at DESC);

CREATE TABLE vehicles (
    id            TEXT PRIMARY KEY,
    vin           TEXT,
    make          TEXT,
    model         TEXT,
    year          INTEGER,
    trim          TEXT,
    engine        TEXT,
    transmission  TEXT,
    discovered_at TEXT NOT NULL
);
-- A VIN identifies a vehicle across sessions; vehicles without one stay
-- distinct rows rather than being merged on a guess.
CREATE UNIQUE INDEX idx_vehicles_vin ON vehicles(vin) WHERE vin IS NOT NULL;

CREATE TABLE connections (
    id              TEXT PRIMARY KEY,
    session_id      TEXT NOT NULL REFERENCES sessions(id),
    adapter_id      TEXT NOT NULL,
    transport       TEXT NOT NULL,
    connected_at    TEXT NOT NULL,
    disconnected_at TEXT,
    firmware        TEXT,
    capabilities    TEXT NOT NULL   -- JSON AdapterCapabilities
);
CREATE INDEX idx_connections_session ON connections(session_id);

CREATE TABLE modules (
    id               TEXT PRIMARY KEY,
    session_id       TEXT NOT NULL REFERENCES sessions(id),
    module_key       TEXT NOT NULL,
    name             TEXT NOT NULL,
    address          TEXT NOT NULL,
    protocol         TEXT NOT NULL,
    identity         TEXT NOT NULL,  -- JSON ModuleIdentity
    software_version TEXT,
    discovered_at    TEXT NOT NULL,
    UNIQUE(session_id, module_key)
);
CREATE INDEX idx_modules_session ON modules(session_id);

CREATE TABLE dtcs (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id       TEXT NOT NULL REFERENCES sessions(id),
    module_id        TEXT NOT NULL REFERENCES modules(id),
    code             TEXT NOT NULL,
    status           TEXT NOT NULL,
    description      TEXT,
    occurrence       INTEGER NOT NULL DEFAULT 1,
    freeze_frame_ref INTEGER REFERENCES session_events(id),
    read_at          TEXT NOT NULL,
    UNIQUE(session_id, module_id, code, status)
);
CREATE INDEX idx_dtcs_session ON dtcs(session_id);

CREATE TABLE measurements (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES sessions(id),
    module_id  TEXT NOT NULL REFERENCES modules(id),
    timestamp  TEXT NOT NULL,
    signal_id  TEXT NOT NULL,
    value      REAL,
    text_value TEXT,
    unit       TEXT,
    raw_value  TEXT NOT NULL   -- hex of the bytes this was decoded from
);
CREATE INDEX idx_measurements_signal ON measurements(session_id, signal_id, timestamp);

CREATE TABLE test_runs (
    id                TEXT PRIMARY KEY,
    session_id        TEXT NOT NULL REFERENCES sessions(id),
    module_id         TEXT REFERENCES modules(id),
    test_id           TEXT NOT NULL,
    risk_level        TEXT NOT NULL,
    requested_by      TEXT NOT NULL,
    confirmed_by_user INTEGER NOT NULL DEFAULT 0,
    started_at        TEXT NOT NULL,
    ended_at          TEXT,
    result            TEXT NOT NULL,
    evidence_ref      INTEGER REFERENCES session_events(id),
    detail            TEXT
);
CREATE INDEX idx_test_runs_session ON test_runs(session_id);

CREATE TABLE agent_traces (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id      TEXT NOT NULL REFERENCES sessions(id),
    message_id      TEXT NOT NULL,
    role            TEXT NOT NULL,
    content         TEXT,
    tool_name       TEXT,
    tool_args_ref   INTEGER REFERENCES session_events(id),
    tool_result_ref INTEGER REFERENCES session_events(id),
    model           TEXT,
    prompt_version  TEXT,
    timestamp       TEXT NOT NULL
);
CREATE INDEX idx_agent_traces_session ON agent_traces(session_id, timestamp);

CREATE TABLE diagnoses (
    id                   TEXT PRIMARY KEY,
    session_id           TEXT NOT NULL REFERENCES sessions(id),
    hypothesis           TEXT NOT NULL,
    confidence           REAL NOT NULL,
    evidence_refs        TEXT NOT NULL,  -- JSON array of session_events.id
    alternatives         TEXT NOT NULL,  -- JSON array
    recommendation       TEXT NOT NULL,
    unresolved_questions TEXT NOT NULL,  -- JSON array
    created_at           TEXT NOT NULL
);
CREATE INDEX idx_diagnoses_session ON diagnoses(session_id);

-- --------------------------------------------------------- flight recorder
-- The append-only event log. Every adapter request and response, every
-- connection transition, every safety decision and every decoded reading lands
-- here in order. `seq` is per-session and gap-free, so a replay is exact and a
-- missing event is detectable.
CREATE TABLE session_events (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES sessions(id),
    seq        INTEGER NOT NULL,
    timestamp  TEXT NOT NULL,
    kind       TEXT NOT NULL,
    payload    TEXT NOT NULL,   -- JSON EventKind
    UNIQUE(session_id, seq)
);
CREATE INDEX idx_events_session_seq ON session_events(session_id, seq);
CREATE INDEX idx_events_kind ON session_events(session_id, kind);

-- Events are a record of what happened. Rewriting history would make the
-- flight recorder worthless as evidence, so the database refuses.
CREATE TRIGGER session_events_are_append_only_update
BEFORE UPDATE ON session_events
BEGIN
    SELECT RAISE(ABORT, 'session_events is append-only');
END;
CREATE TRIGGER session_events_are_append_only_delete
BEFORE DELETE ON session_events
BEGIN
    SELECT RAISE(ABORT, 'session_events is append-only');
END;
"#,
    },
    Migration {
        version: 2,
        name: "persist configuration captures across sessions",
        sql: r#"
-- -------------------------------------------------------- config_captures
-- A module's configuration at one moment, kept so that a baseline taken
-- today can be compared with one taken next week.
--
-- Keyed on the vehicle rather than only the session, deliberately: the whole
-- point is to capture, let somebody change a setting with the vehicle's own
-- controls, and come back later. A capture that died with its session could
-- only ever diff against itself.
--
-- module_key is text, not a number. An 11-bit module is addressed as 7E0 and
-- a 29-bit one as 18DA10F1, and a numeric column silently cannot hold the
-- second.
CREATE TABLE config_captures (
    id          TEXT PRIMARY KEY,
    session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    -- Null until the vehicle has been identified; the capture is still
    -- recorded, because refusing to save one is worse than saving one that
    -- has to be matched up by hand later.
    vehicle_id  TEXT,
    module_key  TEXT NOT NULL,
    label       TEXT,
    taken_at    TEXT NOT NULL,
    -- The ConfigCapture as JSON, exactly as the module returned it.
    capture     TEXT NOT NULL
);
CREATE INDEX config_captures_by_vehicle ON config_captures (vehicle_id, taken_at);
CREATE INDEX config_captures_by_session ON config_captures (session_id);
"#,
    },
    Migration {
        version: 3,
        name: "remember the address a module listens on",
        sql: r#"
-- `address` is where a module answered. That is not where to send it
-- anything: `7E8` answers for `7E0`, and outside the legislated block there is
-- no formula at all. A full scan learns both halves by construction - it sends
-- to an address and records who answered - and used to discard the half it
-- sent to, so body and chassis modules could be discovered and then never
-- spoken to again.
--
-- Nullable, because modules recorded by earlier builds do not have it and a
-- missing value is a fact ("we do not know") rather than a broken row.
ALTER TABLE modules ADD COLUMN request_address TEXT;
"#,
    },
    Migration {
        version: 4,
        name: "hold an imported as-built file against its vehicle",
        sql: r#"
-- ------------------------------------------------------------- as_built
-- The manufacturer's record of how one vehicle was configured at the factory.
--
-- Keyed on the VIN and not on a session or a vehicle row, because that is what
-- the file itself is keyed on. The file contains the VIN it was issued for,
-- and that is the only thing that makes it safe to use: a file whose VIN does
-- not match the vehicle in front of us describes a different vehicle, and
-- applying it would silently hand somebody another truck's configuration.
--
-- One row per VIN. A newer file for the same vehicle replaces the older one:
-- these are snapshots of the same factory record, not a history worth keeping,
-- and the thing worth comparing an old capture against is the live vehicle.
--
-- `source` is how it arrived, so a wrong import is traceable to a file on
-- somebody's disk rather than blamed on the app.
--
-- Never uploaded and never shared. This table is the whole of its life: it is
-- one person's vehicle identity plus its configuration, and it does not leave
-- the machine it was imported on.
CREATE TABLE as_built (
    vin         TEXT PRIMARY KEY,
    imported_at TEXT NOT NULL,
    source      TEXT,
    -- The parsed AsBuiltData as JSON. The original XML is not kept: it is
    -- large, it is the manufacturer's, and everything this app uses is in the
    -- parse.
    data        TEXT NOT NULL
);
"#,
    },
    Migration {
        version: 5,
        name: "remember what has been established about each vehicle",
        sql: r#"
-- ------------------------------------------------------------ knowledge
-- What is known about one vehicle, learned rather than shipped.
--
-- # Why this exists
--
-- Everything else here records what a vehicle *said*. This records what was
-- *concluded*, which is the expensive part and the part that was being thrown
-- away. Two sessions on a 2019 F-250 established that a documented mirror-fold
-- mapping does nothing on it, that its second bus runs at 500 kbit/s, and that
-- both door modules accept writes without security. None of that survived the
-- process exiting, so the next session rediscovered it or, worse, did not.
--
-- # Why negative findings matter as much
--
-- "This does not work here" is as useful as "this does" and costs far more to
-- learn, because nothing suggests it in advance. A store that only kept
-- successes would quietly invite the same failed experiment every week.
--
-- # Keyed on VIN
--
-- One row per fact per vehicle, so a garage with six trucks keeps six sets and
-- nothing leaks between them. `subject` plus `vin` is unique: a finding about
-- the same thing supersedes the older one rather than accumulating, which is
-- what keeps the set small enough to put in front of a model.
CREATE TABLE vehicle_knowledge (
    vin          TEXT NOT NULL,
    -- Stable dotted identifier for what this is about, e.g.
    -- `bus.secondary.rate` or `feature.mirror_fold_on_lock_driver`. Chosen by
    -- the writer and reused so a later finding replaces an earlier one.
    subject      TEXT NOT NULL,
    -- established | ruled_out | observed
    outcome      TEXT NOT NULL,
    -- One sentence, present tense, readable on its own.
    claim        TEXT NOT NULL,
    -- How it is known. A claim with no evidence line is not recorded.
    evidence     TEXT NOT NULL,
    -- Where it sits against `aim_decoders::Authority`, lowest ordinal first.
    authority    TEXT NOT NULL,
    observed_at  TEXT NOT NULL,
    -- The session it came from, when it came from one. Not a foreign key:
    -- knowledge outlives the session that produced it, and deleting old
    -- sessions must not delete what they taught.
    session_id   TEXT,
    PRIMARY KEY (vin, subject)
);

CREATE INDEX idx_knowledge_vin ON vehicle_knowledge(vin, observed_at DESC);
"#,
    },
    Migration {
        version: 6,
        name: "cache what NHTSA vPIC said about each VIN",
        sql: r#"
-- ------------------------------------------------------------- vpic_replies
-- The reply to an on-request lookup of one VIN against the NHTSA vPIC database.
--
-- Keyed on the VIN, because that is what the lookup is keyed on: each VIN is
-- asked about once, and the answer is reused on every later visit and offline.
--
-- One row per VIN. A newer reply replaces the older one: vPIC's decode of a VIN
-- is a public record that does not change, so there is no history worth keeping.
--
-- The body is kept verbatim and parsed on use, so a parser fix applies to
-- replies fetched before it. Never uploaded: asking vPIC is the only time the
-- VIN leaves the machine, and only because somebody asked.
CREATE TABLE vpic_replies (
    vin         TEXT PRIMARY KEY,
    fetched_at  TEXT NOT NULL,
    source_url  TEXT NOT NULL,
    body        TEXT NOT NULL
);
"#,
    },
    Migration {
        version: 7,
        name: "a name for each car, and a dashboard layout per car",
        sql: r#"
-- What the owner calls the car ("the work truck"). Kept apart from what the
-- vehicle reports about itself, which this column never overrides.
ALTER TABLE vehicles ADD COLUMN nickname TEXT;

-- ------------------------------------------------------- dashboard_layouts
-- The Live dashboard as the owner arranged it, one row per car. Keyed on the
-- upper-case VIN, or `default` for cars that gave none. Read by the phone's
-- Live screen and by the Android Auto screen, which is why it lives here and
-- not in the browser's storage. `tiles` is a JSON array, validated by the API.
CREATE TABLE dashboard_layouts (
    vehicle_key TEXT PRIMARY KEY,
    tiles       TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
"#,
    },
    Migration {
        version: 8,
        name: "the last checkup of each car, and kept answers from outside",
        sql: r#"
-- --------------------------------------------------------------- checkups
-- The last complete checkup of each car: what the app shows on connecting to
-- it again, and how it knows whether every computer was asked lately. One row
-- per VIN, upper case. `body` is the result as the API gave it.
CREATE TABLE checkups (
    vin      TEXT PRIMARY KEY,
    taken_at TEXT NOT NULL,
    body     TEXT NOT NULL
);

-- --------------------------------------------------------- online_replies
-- Answers fetched from outside about a KIND of car (recalls for a make, model
-- and year), so each is asked for once in a while and is there without a
-- network. Never keyed on a VIN: nothing asked this way names a vehicle.
CREATE TABLE online_replies (
    subject    TEXT PRIMARY KEY,
    fetched_at TEXT NOT NULL,
    source_url TEXT NOT NULL,
    body       TEXT NOT NULL
);
"#,
    },
    Migration {
        version: 9,
        name: "keep every fact about a vehicle, and what was decided about them",
        sql: r#"
-- --------------------------------------------------------- knowledge ledger
-- `vehicle_knowledge` kept one row per subject, so a newer finding erased the
-- older one. A weak adapter that reached 12 modules replaced a scan that had
-- found 40, and nobody was told. Nothing is erased here: what changes is which
-- fact is shown first, and that is worked out on reading, by `ledger::resolve`.
--
-- All three tables merge by plain union, which is what lets two devices that
-- exchange them in any order, any number of times, end up holding the same.

-- One row per distinct fact. `id` is a digest of everything else in the row,
-- so the same fact found on two devices is one row without being compared.
CREATE TABLE knowledge_facts (
    id        TEXT PRIMARY KEY,
    vin       TEXT NOT NULL,
    subject   TEXT NOT NULL,
    -- established | ruled_out | observed
    outcome   TEXT NOT NULL,
    claim     TEXT NOT NULL,
    evidence  TEXT NOT NULL,
    authority TEXT NOT NULL
);
CREATE INDEX idx_facts_vehicle ON knowledge_facts(vin, subject);

-- When each device saw it: first, and last. Seeing the same thing again on the
-- next visit moves `last_seen_at` and adds no row.
--
-- `device_id` is empty for what was recorded before devices had names, which
-- is treated as this device's own.
CREATE TABLE knowledge_sightings (
    fact_id       TEXT NOT NULL,
    device_id     TEXT NOT NULL,
    first_seen_at TEXT NOT NULL,
    last_seen_at  TEXT NOT NULL,
    -- The session it was last seen in. Not a foreign key, for the reason
    -- vehicle_knowledge gave: knowledge outlives the session that taught it.
    session_id    TEXT,
    PRIMARY KEY (fact_id, device_id)
);

-- What was decided about facts on one subject, by a model or a person, and
-- why. Append only: undoing a decision is another row naming it.
CREATE TABLE knowledge_decisions (
    id         TEXT PRIMARY KEY,
    vin        TEXT NOT NULL,
    subject    TEXT NOT NULL,
    -- same | changed | fuller | both | contradiction | unsure | keep | hide | undo
    action     TEXT NOT NULL,
    -- JSON array of fact ids. Where one fact is shown over others, it is first.
    facts      TEXT NOT NULL,
    -- JSON object, fact id to the condition it holds under. For `both`.
    notes      TEXT NOT NULL,
    reason     TEXT NOT NULL,
    -- `person`, or `model:` and the model's name.
    decided_by TEXT NOT NULL,
    decided_at TEXT NOT NULL,
    device_id  TEXT NOT NULL,
    -- The decision an `undo` takes back.
    target     TEXT
);
CREATE INDEX idx_decisions_vehicle ON knowledge_decisions(vin, subject);

-- ---------------------------------------------------------------- devices
-- What each device calls itself, so a fact can say where it was seen.
CREATE TABLE devices (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- ------------------------------------------------------ what a sync must know
-- An import used to happen once. Repeated, it would bring back the empty car
-- the owner had folded into another, and the file they had removed.
ALTER TABLE vehicles ADD COLUMN nickname_at TEXT;

CREATE TABLE vehicle_merges (
    from_id   TEXT PRIMARY KEY,
    into_id   TEXT NOT NULL,
    -- The surviving car by VIN when it has one: its row id differs by device.
    into_vin  TEXT,
    merged_at TEXT NOT NULL
);

CREATE TABLE forgotten (
    -- as_built | vpic
    kind         TEXT NOT NULL,
    key          TEXT NOT NULL,
    forgotten_at TEXT NOT NULL,
    PRIMARY KEY (kind, key)
);

-- Which files of the sync folder this device has already taken in, or cannot.
-- About this device only: an import does not carry it.
CREATE TABLE sync_files (
    name       TEXT PRIMARY KEY,
    revision   TEXT NOT NULL,
    -- Null when it was taken in; otherwise why it was not.
    problem    TEXT,
    handled_at TEXT NOT NULL
);
"#,
    },
    Migration {
        version: 10,
        name: "keep what was asked and answered",
        sql: r#"
-- ------------------------------------------------------------------ chats
-- Not in `agent_traces`: that belongs to a visit, and showing the assistant a
-- photo needs none. Nothing here refers to another table by foreign key,
-- because a chat outlives the visit it was had in and is kept without it.
CREATE TABLE chats (
    id         TEXT PRIMARY KEY,
    -- The car, once one is known. Null for a chat about a photo.
    vin        TEXT,
    session_id TEXT,
    started_at TEXT NOT NULL,
    device_id  TEXT NOT NULL
);

CREATE TABLE chat_turns (
    id         TEXT PRIMARY KEY,
    chat_id    TEXT NOT NULL,
    seq        INTEGER NOT NULL,
    -- user | assistant
    role       TEXT NOT NULL,
    content    TEXT NOT NULL,
    -- The part of an earlier answer it is about.
    reply_to   TEXT,
    -- How many were sent. They are not kept.
    photos     INTEGER NOT NULL DEFAULT 0,
    videos     INTEGER NOT NULL DEFAULT 0,
    model      TEXT,
    -- JSON array: the names of the tools used to answer.
    tools      TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    -- 1 when its question was asked again. Kept, not shown, and put back by
    -- undoing that. The only thing about a turn that changes.
    replaced   INTEGER NOT NULL DEFAULT 0,
    changed_at TEXT NOT NULL
);
CREATE INDEX idx_chat_turns_chat ON chat_turns(chat_id, seq);
"#,
    },
];

/// Bring `conn` up to the latest schema version, returning that version.
pub fn migrate(conn: &mut Connection) -> AimResult<i64> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS schema_migrations (
             version    INTEGER PRIMARY KEY,
             name       TEXT NOT NULL,
             applied_at TEXT NOT NULL
         );",
    )
    .map_err(storage)?;

    let applied: i64 = conn
        .query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |r| r.get(0))
        .map_err(storage)?;

    for m in MIGRATIONS {
        if m.version <= applied {
            continue;
        }
        let tx = conn.transaction().map_err(storage)?;
        tx.execute_batch(m.sql).map_err(|e| {
            AimError::new(
                ErrorCode::StorageError,
                format!("migration {} ({}) failed: {e}", m.version, m.name),
            )
        })?;
        if m.version == 9 {
            // The ids are digests, which SQL cannot compute.
            crate::ledger::adopt_vehicle_knowledge(&tx)?;
        }
        tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![m.version, m.name, aim_types::now().to_rfc3339()],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
    }

    let current = MIGRATIONS.last().map(|m| m.version).unwrap_or(0);
    conn.pragma_update(None, "user_version", current).map_err(storage)?;
    Ok(current)
}

/// The schema version this build produces.
pub fn latest_version() -> i64 {
    MIGRATIONS.last().map(|m| m.version).unwrap_or(0)
}

fn storage(e: rusqlite::Error) -> AimError {
    AimError::new(ErrorCode::StorageError, e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_versions_are_unique_and_ascending() {
        let mut last = 0;
        for m in MIGRATIONS {
            assert!(m.version > last, "migration {} is out of order", m.version);
            last = m.version;
        }
    }

    #[test]
    fn migrating_is_idempotent() {
        let mut conn = Connection::open_in_memory().unwrap();
        assert_eq!(migrate(&mut conn).unwrap(), latest_version());
        assert_eq!(migrate(&mut conn).unwrap(), latest_version());
        let applied: i64 =
            conn.query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0)).unwrap();
        assert_eq!(applied, MIGRATIONS.len() as i64);
    }

    #[test]
    fn the_user_version_pragma_identifies_the_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, latest_version());
    }

    #[test]
    fn every_table_in_the_handoff_data_model_exists() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        for table in [
            "sessions",
            "vehicles",
            "connections",
            "modules",
            "dtcs",
            "measurements",
            "test_runs",
            "agent_traces",
            "diagnoses",
            "session_events",
        ] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "table {table} is missing");
        }
    }

    #[test]
    fn the_event_log_refuses_updates_and_deletes() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO sessions (id, started_at) VALUES ('ses_1', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_events (session_id, seq, timestamp, kind, payload)
             VALUES ('ses_1', 1, '2026-01-01T00:00:00Z', 'session_started', '{}')",
            [],
        )
        .unwrap();

        let update = conn.execute("UPDATE session_events SET kind = 'tampered'", []);
        assert!(update.is_err(), "the event log must reject updates");
        let delete = conn.execute("DELETE FROM session_events", []);
        assert!(delete.is_err(), "the event log must reject deletes");

        let still_there: i64 =
            conn.query_row("SELECT COUNT(*) FROM session_events", [], |r| r.get(0)).unwrap();
        assert_eq!(still_there, 1);
    }
}
