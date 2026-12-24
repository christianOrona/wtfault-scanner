//! What a person asked, and what the assistant answered.
//!
//! Kept so that a conversation outlives the app being closed, and so that the
//! next one can build on it. A chat is about one car, or about none yet: one
//! that began with a photo is filed under the car that is connected during it.
//!
//! # Merging
//!
//! Turns are only ever added, and nothing about one changes but whether it was
//! replaced, by the person asking again or taking that back. The newest change
//! wins. So two devices that exchange chats, in any order and any number of
//! times, end up with the same ones.
//!
//! A deleted chat is gone, words and all. Its id is remembered, so a device
//! that still has it deletes it too rather than bringing it back.
//!
//! # What an answer is worth
//!
//! It is what a model said. Nothing here is read as a fact about a car.

use crate::store::{remember_forgotten, storage, SessionStore};
use aim_types::AimResult;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// The kind a deleted chat is remembered under.
const KIND: &str = "chat";

/// How much of the first question names a chat.
const TITLE: usize = 80;

/// The car and the visit a chat is about, as far as they are known.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ChatPlace {
    /// The car. `None` before one is connected, or when it gives no VIN.
    pub vin: Option<String>,
    /// The visit.
    pub session_id: Option<String>,
}

/// One thing said, to be kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTurn {
    /// Its id, unlike any other.
    pub id: String,
    /// Whether the assistant said it, rather than the person.
    pub by_assistant: bool,
    /// The words.
    pub content: String,
    /// The part of an earlier answer it is about.
    pub reply_to: Option<String>,
    /// How many photos were sent with it. The photos are not kept.
    pub photos: u32,
    /// How many videos.
    pub videos: u32,
    /// The model that answered.
    pub model: Option<String>,
    /// The names of the tools it used to answer.
    pub tools: Vec<String>,
}

/// One thing said, as kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatTurn {
    /// Its id.
    pub id: String,
    /// `user` or `assistant`.
    pub role: String,
    /// The words.
    pub content: String,
    /// The part of an earlier answer it is about.
    pub reply_to: Option<String>,
    /// How many photos were sent with it.
    pub photos: u32,
    /// How many videos.
    pub videos: u32,
    /// The model that answered.
    pub model: Option<String>,
    /// The names of the tools it used to answer.
    pub tools: Vec<String>,
    /// When, RFC 3339.
    pub created_at: String,
}

/// A chat, for a list of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatSummary {
    /// Its id.
    pub id: String,
    /// What it is about.
    #[serde(flatten)]
    pub place: ChatPlace,
    /// The first question, shortened.
    pub title: String,
    /// When it began, RFC 3339.
    pub started_at: String,
    /// When something was last said, RFC 3339.
    pub updated_at: String,
    /// The device it began on.
    pub device_id: String,
    /// How many questions are in it.
    pub questions: u32,
}

/// The start of a question, cut at a word.
fn title(question: &str) -> String {
    let words = question.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= TITLE {
        return words;
    }
    let cut: String = words.chars().take(TITLE).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{cut}…")
}

fn deleted(conn: &Connection, id: &str) -> AimResult<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM forgotten WHERE kind = ?1 AND key = UPPER(?2))",
        [KIND, id],
        |r| r.get(0),
    )
    .map_err(storage)
}

impl SessionStore {
    /// Add a turn to a chat, beginning the chat if this is its first.
    ///
    /// `place` fills in what the chat does not know yet and changes nothing it
    /// does. Adding a turn twice adds it once. False when the chat was
    /// deleted, here or on another device: it stays deleted.
    pub fn add_chat_turn(&self, chat: &str, place: &ChatPlace, turn: &NewTurn) -> AimResult<bool> {
        let (device, now) = (self.device_id(), aim_types::now().to_rfc3339());
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction().map_err(storage)?;
        if deleted(&tx, chat)? {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO chats (id, vin, session_id, started_at, device_id)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                 vin        = COALESCE(vin, excluded.vin),
                 session_id = COALESCE(session_id, excluded.session_id)",
            params![
                chat,
                place.vin.as_deref().map(str::to_ascii_uppercase),
                place.session_id,
                now,
                device
            ],
        )
        .map_err(storage)?;
        tx.execute(
            "INSERT OR IGNORE INTO chat_turns
                    (id, chat_id, seq, role, content, reply_to, photos, videos, model, tools,
                     created_at, replaced, changed_at)
             SELECT ?1, ?2, COALESCE(MAX(seq), 0) + 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?10
             FROM chat_turns WHERE chat_id = ?2",
            params![
                turn.id,
                chat,
                if turn.by_assistant { "assistant" } else { "user" },
                turn.content,
                turn.reply_to,
                turn.photos,
                turn.videos,
                turn.model,
                serde_json::json!(turn.tools).to_string(),
                now
            ],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(true)
    }

    /// Take turns out of a chat because their question was asked again, or put
    /// them back. They are kept either way.
    pub fn set_turns_replaced(
        &self,
        chat: &str,
        turns: &[String],
        replaced: bool,
    ) -> AimResult<()> {
        let now = aim_types::now().to_rfc3339();
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction().map_err(storage)?;
        for id in turns {
            tx.execute(
                "UPDATE chat_turns SET replaced = ?3, changed_at = ?4
                 WHERE id = ?1 AND chat_id = ?2 AND replaced <> ?3",
                params![id, chat, replaced, now],
            )
            .map_err(storage)?;
        }
        tx.commit().map_err(storage)
    }

    /// Every chat with something in it, the last spoken in first.
    pub fn chats(&self) -> AimResult<Vec<ChatSummary>> {
        self.summaries(None)
    }

    fn summaries(&self, only: Option<&str>) -> AimResult<Vec<ChatSummary>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT c.id, c.vin, c.session_id, c.started_at, c.device_id,
                        (SELECT t.content FROM chat_turns t
                         WHERE t.chat_id = c.id AND t.replaced = 0 AND t.role = 'user'
                         ORDER BY t.seq, julianday(t.created_at), t.id LIMIT 1),
                        (SELECT t.created_at FROM chat_turns t
                         WHERE t.chat_id = c.id AND t.replaced = 0
                         ORDER BY julianday(t.created_at) DESC, t.id DESC LIMIT 1) AS updated_at,
                        (SELECT COUNT(*) FROM chat_turns t
                         WHERE t.chat_id = c.id AND t.replaced = 0 AND t.role = 'user')
                 FROM chats c
                 WHERE updated_at IS NOT NULL AND (?1 IS NULL OR c.id = ?1)
                 ORDER BY julianday(updated_at) DESC, c.id",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([only], |r| {
                Ok(ChatSummary {
                    id: r.get(0)?,
                    place: ChatPlace { vin: r.get(1)?, session_id: r.get(2)? },
                    started_at: r.get(3)?,
                    device_id: r.get(4)?,
                    title: title(&r.get::<_, Option<String>>(5)?.unwrap_or_default()),
                    updated_at: r.get(6)?,
                    questions: r.get(7)?,
                })
            })
            .map_err(storage)?;
        rows.collect::<Result<_, _>>().map_err(storage)
    }

    /// What a chat is about, or `None` when there is no such chat.
    pub fn chat_place(&self, id: &str) -> AimResult<Option<ChatPlace>> {
        self.lock()?
            .query_row("SELECT vin, session_id FROM chats WHERE id = ?1", [id], |r| {
                Ok(ChatPlace { vin: r.get(0)?, session_id: r.get(1)? })
            })
            .optional()
            .map_err(storage)
    }

    /// One chat, and what is said in it, without what was replaced.
    pub fn chat(&self, id: &str) -> AimResult<Option<(ChatSummary, Vec<ChatTurn>)>> {
        let Some(summary) = self.summaries(Some(id))?.pop() else { return Ok(None) };
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, role, content, reply_to, photos, videos, model, tools, created_at
                 FROM chat_turns WHERE chat_id = ?1 AND replaced = 0
                 ORDER BY seq, julianday(created_at), id",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([id], |r| {
                Ok(ChatTurn {
                    id: r.get(0)?,
                    role: r.get(1)?,
                    content: r.get(2)?,
                    reply_to: r.get(3)?,
                    photos: r.get(4)?,
                    videos: r.get(5)?,
                    model: r.get(6)?,
                    // Names only, so one that cannot be read costs nothing.
                    tools: serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or_default(),
                    created_at: r.get(8)?,
                })
            })
            .map_err(storage)?;
        Ok(Some((summary, rows.collect::<Result<_, _>>().map_err(storage)?)))
    }

    /// Delete a chat and every word in it, here and, when they next sync, on
    /// the person's other devices. Returns whether there was one.
    pub fn delete_chat(&self, id: &str) -> AimResult<bool> {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction().map_err(storage)?;
        tx.execute("DELETE FROM chat_turns WHERE chat_id = ?1", [id]).map_err(storage)?;
        let n = tx.execute("DELETE FROM chats WHERE id = ?1", [id]).map_err(storage)?;
        if n > 0 {
            remember_forgotten(&tx, KIND, id)?;
        }
        tx.commit().map_err(storage)?;
        Ok(n > 0)
    }
}

/// Take in another database's chats, attached as `src`. Returns how many this
/// one had never seen.
///
/// After `forgotten` has been merged, so that what either side deleted goes.
pub(crate) fn merge_chats(tx: &Connection) -> AimResult<u64> {
    let before: i64 = count(tx)?;
    tx.execute_batch(
        "INSERT INTO main.chats (id, vin, session_id, started_at, device_id)
             SELECT id, vin, session_id, started_at, device_id FROM src.chats
             WHERE true
             -- Both can have filed one chat that was about nothing yet. Which
             -- is kept does not matter, only that both keep the same.
             ON CONFLICT(id) DO UPDATE SET
                 vin        = COALESCE(MIN(vin, excluded.vin), vin, excluded.vin),
                 session_id = COALESCE(MIN(session_id, excluded.session_id),
                                       session_id, excluded.session_id);

         INSERT INTO main.chat_turns
                (id, chat_id, seq, role, content, reply_to, photos, videos, model, tools,
                 created_at, replaced, changed_at)
             SELECT id, chat_id, seq, role, content, reply_to, photos, videos, model, tools,
                    created_at, replaced, changed_at
             FROM src.chat_turns
             WHERE true
             ON CONFLICT(id) DO UPDATE SET
                 replaced = excluded.replaced, changed_at = excluded.changed_at
             WHERE julianday(excluded.changed_at) > julianday(changed_at)
                OR (julianday(excluded.changed_at) = julianday(changed_at)
                    AND excluded.replaced > replaced);

         DELETE FROM main.chats WHERE EXISTS (
             SELECT 1 FROM main.forgotten f WHERE f.kind = 'chat' AND f.key = UPPER(chats.id));
         DELETE FROM main.chat_turns WHERE chat_id NOT IN (SELECT id FROM main.chats);",
    )
    .map_err(storage)?;
    Ok(count(tx)?.saturating_sub(before).max(0) as u64)
}

fn count(conn: &Connection) -> AimResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM main.chats", [], |r| r.get(0)).map_err(storage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_question_cut_at_a_word() {
        assert_eq!(title("  Why does\nit shake? "), "Why does it shake?");
        let long = title(&"brake ".repeat(40));
        assert!(long.ends_with("brake…") && long.chars().count() <= TITLE + 1, "{long}");
        assert_eq!(title(&"é".repeat(200)).chars().count(), TITLE + 1);
    }
}
