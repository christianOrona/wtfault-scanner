//! Past chats: keeping each question and answer as it happens, and the list.
//!
//! The page names every chat and turn, because it has to be able to say which
//! ones an edit replaced even when the answer never came. The words are the
//! page's too, for the person's side. The assistant's side is written here,
//! from what the model said, so that no client can put words in its mouth.

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use aim_session::{ChatPlace, ChatSummary, NewTurn};
use aim_types::{AimError, ErrorCode};
use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

/// How a question is to be kept, sent along with it.
#[derive(Debug, Clone, Deserialize)]
pub struct Keep {
    /// The chat it is in, new or not.
    pub chat_id: String,
    /// What to call the question.
    pub question_id: String,
    /// What to call the answer, if there is one.
    pub answer_id: String,
    /// The question as the person typed it.
    pub text: String,
    /// The part of an earlier answer it is about.
    #[serde(default)]
    pub reply_to: Option<String>,
    /// The turns it takes the place of, when it was asked again.
    #[serde(default)]
    pub replaces: Vec<String>,
}

/// An id a client made up: safe to store, and no longer than it needs to be.
fn check(id: &str) -> ApiResult<()> {
    let plain = id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    match plain && (8..=64).contains(&id.len()) {
        true => Ok(()),
        false => Err(ApiError::bad_request("that is not an id a chat can have")),
    }
}

/// The car that is connected and its visit, or `None` with nothing connected.
/// Never waits for a scan: the last snapshot says the same thing.
async fn here(state: &AppState) -> Option<ChatPlace> {
    let now = state
        .peek_service_now(|s| ChatPlace {
            vin: s.vehicle().and_then(|v| v.vin.clone()),
            session_id: Some(s.session_id().as_str().to_string()),
        })
        .await;
    match now {
        Ok(place) => place,
        Err(_) => {
            let slot = state.last_adapter.lock().ok()?;
            let last = slot.as_ref()?;
            Some(ChatPlace {
                vin: last["vehicle"]["vin"].as_str().map(String::from),
                session_id: last["session_id"].as_str().map(String::from),
            })
        }
    }
}

/// Whether a chat about `chat` can go on with `now` connected.
///
/// Not with another car: the assistant would read that one, and answer about
/// it in a conversation about this one.
fn can_continue(chat: &ChatPlace, now: Option<&ChatPlace>) -> bool {
    let Some(now) = now else { return true };
    if chat.session_id.is_some() && chat.session_id == now.session_id {
        return true;
    }
    match &chat.vin {
        Some(vin) => now.vin.as_ref().is_some_and(|v| v.eq_ignore_ascii_case(vin)),
        // About nothing yet, or about a car that would not say which it is.
        None => chat.session_id.is_none(),
    }
}

impl Keep {
    /// Check the ids, and that the chat is not about another car.
    pub async fn check(&self, state: &AppState) -> ApiResult<()> {
        check(&self.chat_id)?;
        check(&self.question_id)?;
        check(&self.answer_id)?;
        let Some(chat) = state.store.chat_place(&self.chat_id)? else { return Ok(()) };
        match can_continue(&chat, here(state).await.as_ref()) {
            true => Ok(()),
            false => Err(ApiError::new(AimError::new(
                ErrorCode::PreconditionFailed,
                "This chat is about a car, and it is not the one connected, or that one has not \
                 been identified yet. Start a new chat to ask about it.",
            ))),
        }
    }

    /// Keep the question. Whether it was: not when the chat was deleted. A
    /// question that cannot be kept is still answered.
    pub async fn question(&self, state: &AppState, photos: u32, videos: u32) -> bool {
        let turn = NewTurn {
            id: self.question_id.clone(),
            content: self.text.clone(),
            reply_to: self.reply_to.clone(),
            photos,
            videos,
            ..NewTurn::default()
        };
        let kept = self.add(state, &turn).await;
        if kept && !self.replaces.is_empty() {
            if let Err(e) = state.store.set_turns_replaced(&self.chat_id, &self.replaces, true) {
                tracing::warn!(error = %e.message, "an edited question still shows its old one");
            }
        }
        kept
    }

    /// Keep the answer.
    pub async fn answer(&self, state: &AppState, content: String, tools: Vec<String>) -> bool {
        let turn = NewTurn {
            id: self.answer_id.clone(),
            by_assistant: true,
            content,
            tools,
            ..NewTurn::default()
        };
        self.add(state, &turn).await
    }

    async fn add(&self, state: &AppState, turn: &NewTurn) -> bool {
        // Asked each time: a car can be identified while an answer is written.
        let place = here(state).await.unwrap_or_default();
        state.store.add_chat_turn(&self.chat_id, &place, turn).unwrap_or_else(|e| {
            tracing::warn!(error = %e.message, "a chat was not kept");
            false
        })
    }
}

/// A chat as the page shows it: with the car's name, and without its VIN.
fn view(chat: &ChatSummary, state: &AppState, now: Option<&ChatPlace>) -> Value {
    let vin = chat.place.vin.as_deref();
    let this_car = now.is_some_and(|n| {
        (chat.place.session_id.is_some() && chat.place.session_id == n.session_id)
            || (vin.is_some() && vin == n.vin.as_deref())
    });
    json!({
        "id": chat.id,
        "title": chat.title,
        "car": vin.and_then(|v| car_name(state, v)),
        "has_car": vin.is_some() || chat.place.session_id.is_some(),
        "this_car": this_car,
        "can_continue": can_continue(&chat.place, now),
        // Why not, when it cannot: this car is another, or has not said.
        "car_unknown": now.is_some_and(|n| n.vin.is_none()),
        "started_at": chat.started_at,
        "updated_at": chat.updated_at,
        "questions": chat.questions,
    })
}

fn car_name(state: &AppState, vin: &str) -> Option<String> {
    let entry = state
        .store
        .garage()
        .ok()?
        .into_iter()
        .find(|e| e.vehicle.vin.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(vin)))?;
    let decoded = state
        .store
        .vpic_reply(vin)
        .ok()
        .flatten()
        .and_then(|r| aim_decoders::vpic::parse_decode_vin_values(&r.body).ok());
    let name = aim_diagnostics::VehicleName::new(&entry.vehicle, decoded.as_ref()).text;
    entry.nickname.or(Some(name)).filter(|n| !n.trim().is_empty())
}

/// `GET /api/v1/chats`: every chat, the last spoken in first.
pub async fn list(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let now = here(&state).await;
    let chats = state.store.chats()?;
    let chats: Vec<Value> = chats.iter().map(|c| view(c, &state, now.as_ref())).collect();
    Ok(Json(json!({ "chats": chats })))
}

fn not_there() -> ApiError {
    ApiError::new(AimError::new(ErrorCode::NotFound, "there is no such chat any more"))
}

/// `GET /api/v1/chats/{id}`: one chat and what was said in it.
pub async fn read(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let (summary, turns) = state.store.chat(&id)?.ok_or_else(not_there)?;
    let now = here(&state).await;
    let mut out = view(&summary, &state, now.as_ref());
    out["turns"] = json!(turns);
    Ok(Json(out))
}

/// `DELETE /api/v1/chats/{id}`: every word of it, on every device that syncs.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    match state.store.delete_chat(&id)? {
        true => Ok(Json(json!({ "deleted": true }))),
        false => Err(not_there()),
    }
}

/// Which turns of a chat to show and which not to.
#[derive(Debug, Deserialize)]
pub struct Shown {
    /// Bring these back.
    #[serde(default)]
    show: Vec<String>,
    /// Take these out.
    #[serde(default)]
    hide: Vec<String>,
}

/// `POST /api/v1/chats/{id}/turns`: undo having asked something again.
pub async fn set_shown(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Shown>,
) -> ApiResult<Json<Value>> {
    state.store.set_turns_replaced(&id, &body.hide, true)?;
    state.store.set_turns_replaced(&id, &body.show, false)?;
    Ok(Json(json!({ "done": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(vin: Option<&str>, session: Option<&str>) -> ChatPlace {
        ChatPlace { vin: vin.map(String::from), session_id: session.map(String::from) }
    }

    #[test]
    fn a_chat_goes_on_with_its_own_car_or_with_none() {
        let truck = place(Some("A"), Some("s1"));
        assert!(can_continue(&truck, None), "to talk about what was said");
        assert!(can_continue(&truck, Some(&place(Some("a"), Some("s2")))));
        assert!(!can_continue(&truck, Some(&place(Some("B"), Some("s2")))));
        assert!(!can_continue(&truck, Some(&place(None, Some("s2")))), "it might be another");
        // About a photo: any car will do.
        assert!(can_continue(&place(None, None), Some(&place(Some("B"), Some("s2")))));
        // A car with no VIN is only ever itself during its own visit.
        let unnamed = place(None, Some("s1"));
        assert!(can_continue(&unnamed, Some(&place(None, Some("s1")))));
        assert!(!can_continue(&unnamed, Some(&place(None, Some("s2")))));
    }

    #[test]
    fn an_id_is_plain() {
        assert!(check("chat_0123abcd").is_ok());
        for bad in ["", "short", "chat_../../x", "chat 1234567", &"a".repeat(65)] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
