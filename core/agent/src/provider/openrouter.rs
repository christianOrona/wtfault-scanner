//! OpenRouter, and its free models.
//!
//! OpenRouter speaks the OpenAI dialect, so the transport is [`OpenAiProvider`].
//! What this adds is the part that makes the free models usable without
//! babysitting them:
//!
//! - **`auto:free`** picks the newest free model that can call tools, from
//!   OpenRouter's public catalogue, instead of making the person choose one
//!   and notice when it is withdrawn. See [`super::free_models`].
//! - **Rotation.** Free models are shared and often busy. When the one
//!   answering is rate limited, overloaded or no longer served, the turn is
//!   retried on the next one, and the one that worked is tried first next time.
//!   One that is only slow keeps running while the next is asked as well.
//! - **The daily allowance is not a busy model.** OpenRouter caps free
//!   requests per account per day. Every model answers 429 once that is used
//!   up, so trying the others would only burn time and print five failures.
//!   It stops at once and says what ran out and when it comes back.

use super::free_models::{free_tool_models, image_input};
use super::openai::OpenAiProvider;
use super::{status_error, transport_error, ChatRequest, ChatResponse, LlmProvider, ProviderInfo};
use crate::error::{AgentError, Secret};
use crate::pictures::{self, Sight};
use futures_util::stream::{FuturesUnordered, StreamExt};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// OpenRouter's API.
pub const BASE_URL: &str = "https://openrouter.ai/api/v1";

/// The model setting that means "the best free model available right now".
pub const AUTO_FREE: &str = "auto:free";

/// How long a fetched catalogue is trusted. Free models come and go over days,
/// not minutes, and the fetch is one more request before the first answer.
const CATALOGUE_TTL: Duration = Duration::from_secs(60 * 60);

/// Models tried for one turn before giving up. Five busy models in a row means
/// OpenRouter's free pool is having a bad moment, not that a sixth will help.
const MAX_ATTEMPTS: usize = 5;

/// How long one model may think before the next is asked as well. The slow one
/// is not dropped: whichever answers first is the answer. Long enough that a
/// model that is merely thinking rarely costs a second request of the day's 50.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long a person waits for one turn, however many models were asked.
const GIVE_UP: Duration = Duration::from_secs(5 * 60);

/// Sent so OpenRouter can attribute the traffic to this app, as its API asks.
/// Names the project; carries nothing about the person or the vehicle.
const APP_URL: &str = "https://github.com/christianOrona/wtfault-scanner";
const APP_TITLE: &str = "WTFault Scanner";

/// An OpenRouter account, asking either for one model or for `auto:free`.
pub struct OpenRouterProvider {
    id: String,
    label: String,
    model: String,
    base_url: String,
    api_key: Secret,
    inner: OpenAiProvider,
    http: reqwest::Client,
    rotation: Mutex<Rotation>,
    patience: Duration,
    give_up: Duration,
}

#[derive(Default)]
struct Rotation {
    /// Free model ids, best first.
    catalogue: Vec<String>,
    /// Whether each listed model, free or not, accepts an image.
    image_input: HashMap<String, bool>,
    fetched: Option<Instant>,
    /// The model that answered last, tried first next time.
    preferred: Option<String>,
}

impl OpenRouterProvider {
    /// Build a provider. An empty `model` means [`AUTO_FREE`].
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        model: impl Into<String>,
        base_url: Option<&str>,
        api_key: Secret,
    ) -> Result<Self, AgentError> {
        let id = id.into();
        let label = label.into();
        let model = model.into();
        let model = if model.trim().is_empty() { AUTO_FREE.to_string() } else { model };
        let base_url = base_url.unwrap_or(BASE_URL).trim_end_matches('/').to_string();
        let inner = OpenAiProvider::new(&id, &label, &model, &base_url, Some(api_key.clone()))?
            .with_header("HTTP-Referer", APP_URL)
            .with_header("X-Title", APP_TITLE);
        Ok(Self {
            id,
            label,
            model,
            base_url,
            api_key,
            inner,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|e| AgentError::Settings(e.to_string()))?,
            rotation: Mutex::new(Rotation::default()),
            patience: PATIENCE,
            give_up: GIVE_UP,
        })
    }

    fn is_auto(&self) -> bool {
        self.model == AUTO_FREE
    }

    /// The free models, best first, fetched when the cached list is stale.
    async fn catalogue(&self) -> Result<Vec<String>, AgentError> {
        if let Ok(r) = self.rotation.lock() {
            if r.fetched.is_some_and(|t| t.elapsed() < CATALOGUE_TTL) && !r.catalogue.is_empty() {
                return Ok(r.catalogue.clone());
            }
        }

        let endpoint = format!("{}/models", self.base_url);
        let res = self
            .http
            .get(&endpoint)
            .send()
            .await
            .map_err(|e| transport_error(&self.label, &endpoint, e))?;
        let status = res.status().as_u16();
        let text = res.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(status_error(&self.label, status, &text, None));
        }
        let ids: Vec<String> = free_tool_models(&text)
            .map_err(|e| AgentError::MalformedResponse {
                provider: self.label.clone(),
                detail: format!("the model list could not be read: {e}"),
            })?
            .into_iter()
            .map(|m| m.id)
            .collect();

        if let Ok(mut r) = self.rotation.lock() {
            r.catalogue = ids.clone();
            r.image_input = image_input(&text);
            r.fetched = Some(Instant::now());
        }
        Ok(ids)
    }

    /// Whether `model` accepts an image, by the list last fetched.
    fn listed_sight(&self, model: &str) -> Sight {
        match self.rotation.lock().ok().and_then(|r| r.image_input.get(model).copied()) {
            Some(true) => Sight::Yes,
            Some(false) => Sight::No,
            None => Sight::Unknown,
        }
    }

    /// The order to try models in for the next turn. With `pictures`, only
    /// those known to accept one.
    async fn candidates(&self, pictures: bool) -> Result<Vec<String>, AgentError> {
        let mut catalogue = self.catalogue().await?;
        if pictures {
            catalogue.retain(|m| self.listed_sight(m) == Sight::Yes);
        }
        if catalogue.is_empty() {
            return Err(AgentError::Api {
                provider: self.label.clone(),
                status: 404,
                message: "OpenRouter lists no free model that can call tools right now. Pick a \
                          specific model instead, or try again later."
                    .into(),
            });
        }
        let preferred = self.rotation.lock().ok().and_then(|r| r.preferred.clone());
        Ok(order(catalogue, preferred.as_deref()))
    }

    fn remember(&self, model: &str) {
        if let Ok(mut r) = self.rotation.lock() {
            r.preferred = Some(model.to_string());
        }
    }

    /// Take a withdrawn model out of the cached catalogue, so the turns left
    /// in this hour do not each spend an attempt on it.
    fn forget(&self, model: &str) {
        if let Ok(mut r) = self.rotation.lock() {
            r.catalogue.retain(|m| m != model);
            if r.preferred.as_deref() == Some(model) {
                r.preferred = None;
            }
        }
    }

    /// Turn a 429 that means "today's free allowance is gone" into an error
    /// that says so; leave every other error as it is.
    fn explain(&self, e: AgentError) -> AgentError {
        match daily_limit_detail(&e) {
            Some(detail) => AgentError::DailyLimit { provider: self.label.clone(), detail },
            None => e,
        }
    }
}

/// `catalogue` with `preferred` moved to the front, when it is still listed.
fn order(mut catalogue: Vec<String>, preferred: Option<&str>) -> Vec<String> {
    if let Some(p) = preferred {
        if let Some(i) = catalogue.iter().position(|m| m == p) {
            let m = catalogue.remove(i);
            catalogue.insert(0, m);
        }
    }
    catalogue
}

/// Whether the next free model could succeed where this one failed.
///
/// Busy, overloaded, withdrawn or broken: all about the model. So is a
/// connection that ended while it was thinking. A rejected key, an unreachable
/// network or a refusal would fail the same way everywhere.
fn worth_another_model(e: &AgentError) -> bool {
    match e {
        AgentError::RateLimited { .. }
        | AgentError::ConnectionLost { .. }
        | AgentError::MalformedResponse { .. } => true,
        AgentError::Api { status, .. } => {
            matches!(status, 404 | 408 | 409 | 429) || *status >= 500 || withdrawn(e)
        }
        _ => false,
    }
}

/// Whether `e` says the model id no longer exists.
///
/// OpenRouter answers a retired id with 400 "<id> is not a valid model ID"
/// rather than 404. The catalogue is cached for an hour, so a model withdrawn
/// inside that hour is still offered, and a 400 on its own would otherwise
/// end the turn as if the request itself were wrong.
fn withdrawn(e: &AgentError) -> bool {
    matches!(e, AgentError::Api { status: 400, message, .. }
        if message.to_ascii_lowercase().contains("not a valid model"))
}

/// When `e` is OpenRouter saying the account's free requests for the day are
/// used up, what to tell the person.
fn daily_limit_detail(e: &AgentError) -> Option<String> {
    let AgentError::RateLimited { message: Some(message), .. } = e else { return None };
    let lower = message.to_ascii_lowercase();
    if !(lower.contains("per-day") || lower.contains("per day")) {
        return None;
    }
    Some(format!(
        "the free allowance for today is used up (OpenRouter said: \"{message}\"). Free models \
         allow 50 requests a day per account, or 1,000 once the account has bought $10 of \
         credit, and the count resets at midnight UTC. One inspection takes roughly 10 to 30 \
         requests."
    ))
}

#[async_trait::async_trait]
impl LlmProvider for OpenRouterProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn label(&self) -> &str {
        &self.label
    }
    fn model(&self) -> &str {
        &self.model
    }

    async fn chat(&self, request: &ChatRequest) -> Result<ChatResponse, AgentError> {
        if !self.is_auto() {
            return self.inner.chat_with(&self.model, request).await.map_err(|e| self.explain(e));
        }

        let pictures = !pictures::all(&request.messages).is_empty();
        let mut rest = self.candidates(pictures).await?;
        rest.truncate(MAX_ATTEMPTS);
        let mut rest = rest.into_iter();
        let ask = |model: String| async move {
            let answer = self.inner.chat_with(&model, request).await;
            (model, answer)
        };

        let give_up = Instant::now() + self.give_up;
        let mut asked = FuturesUnordered::new();
        let mut last = None;
        loop {
            if asked.is_empty() {
                match rest.next() {
                    Some(model) => asked.push(ask(model)),
                    None => break,
                }
            }
            let left = give_up.saturating_duration_since(Instant::now());
            let wait = if rest.len() > 0 { left.min(self.patience) } else { left };
            match tokio::time::timeout(wait, asked.next()).await {
                Ok(Some((model, Ok(response)))) => {
                    self.remember(&model);
                    return Ok(response);
                }
                Ok(Some((model, Err(e)))) => {
                    let e = self.explain(e);
                    if withdrawn(&e) {
                        self.forget(&model);
                    }
                    if worth_another_model(&e) {
                        tracing::warn!(model = %model, error = %e, "free model failed; trying the next");
                        asked.extend(rest.next().map(ask));
                    } else if asked.is_empty() {
                        return Err(e);
                    } else {
                        // No use asking anyone else, but one asked before this
                        // may still answer.
                        rest = Vec::new().into_iter();
                    }
                    last = Some(e);
                }
                Ok(None) => {}
                Err(_) if give_up <= Instant::now() => {
                    last = Some(AgentError::Api {
                        provider: self.label.clone(),
                        status: 408,
                        message: format!(
                            "no free model answered within {} minutes. They are busy: try again \
                             later, or pick a specific model.",
                            self.give_up.as_secs() / 60
                        ),
                    });
                    break;
                }
                Err(_) => {
                    tracing::warn!("a free model is slow; asking the next as well");
                    asked.extend(rest.next().map(ask));
                }
            }
        }
        Err(last.unwrap_or_else(|| AgentError::Api {
            provider: self.label.clone(),
            status: 503,
            message: "no free model answered".into(),
        }))
    }

    async fn sees_pictures(&self) -> Sight {
        // A list that cannot be fetched settles nothing here: the turn itself
        // is about to fail for the same reason, and says it better.
        let Ok(catalogue) = self.catalogue().await else { return Sight::Unknown };
        if !self.is_auto() {
            return self.listed_sight(&self.model);
        }
        match catalogue.iter().any(|m| self.listed_sight(m) == Sight::Yes) {
            true => Sight::Yes,
            false => Sight::No,
        }
    }

    /// Check the key, and list what `auto:free` would choose from.
    async fn probe(&self) -> Result<ProviderInfo, AgentError> {
        let started = Instant::now();
        let endpoint = format!("{}/key", self.base_url);
        let res = self
            .http
            .get(&endpoint)
            .header("authorization", format!("Bearer {}", self.api_key.expose()))
            .send()
            .await
            .map_err(|e| transport_error(&self.label, &endpoint, e))?;
        let status = res.status().as_u16();
        let text = res.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(status_error(&self.label, status, &text, None));
        }
        let key: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let free_tier = key.pointer("/data/is_free_tier").and_then(|v| v.as_bool());

        let catalogue = self.catalogue().await?;
        let mut models = vec![AUTO_FREE.to_string()];
        models.extend(catalogue.iter().cloned());

        let account = match free_tier {
            Some(true) => {
                "The key works. The account has no credit, so free models allow 50 \
                           requests a day."
            }
            Some(false) => {
                "The key works. The account has credit, so free models allow 1,000 \
                            requests a day."
            }
            None => "The key works.",
        };
        let choice = if self.is_auto() {
            match catalogue.first() {
                Some(first) => format!(
                    " {} free models can call tools; Automatic starts with {first} and moves \
                     on when one is busy.",
                    catalogue.len()
                ),
                None => " OpenRouter lists no free model that can call tools right now.".into(),
            }
        } else if catalogue.iter().any(|m| m == &self.model) {
            format!(" {} is free.", self.model)
        } else {
            format!(
                " {} is not one of the free models, so requests to it are billed to the \
                 OpenRouter account's credit.",
                self.model
            )
        };

        Ok(ProviderInfo {
            reachable: true,
            models,
            elapsed_ms: started.elapsed().as_millis() as u64,
            detail: Some(format!("{account}{choice}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An OpenRouter on this machine with free models `slow` (listed first) and
    /// `quick`. `reply` says what each does: wait this long, then answer with
    /// this status.
    fn fake(reply: fn(&str) -> (Duration, u16)) -> String {
        use std::io::{BufRead, BufReader, Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let (mut line, mut path, mut length) = (String::new(), String::new(), 0);
                    while reader.read_line(&mut line).unwrap_or(0) > 0 && !line.trim().is_empty() {
                        if path.is_empty() {
                            path = line.clone();
                        }
                        let lower = line.to_ascii_lowercase();
                        if let Some(n) = lower.strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap();
                        }
                        line.clear();
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let (status, answer) = if path.contains("/models") {
                        let model = |id: &str, created: u32| {
                            serde_json::json!({
                                "id": id, "created": created, "context_length": 200_000,
                                "pricing": {"prompt": "0", "completion": "0"},
                                "supported_parameters": ["tools"],
                            })
                        };
                        (200, serde_json::json!({"data": [model("slow", 2), model("quick", 1)]}))
                    } else {
                        let asked: serde_json::Value = serde_json::from_slice(&body).unwrap();
                        let model = asked["model"].as_str().unwrap().to_string();
                        let (wait, status) = reply(&model);
                        std::thread::sleep(wait);
                        if status == HANGS_UP {
                            return;
                        }
                        (
                            status,
                            serde_json::json!({
                                "error": {"message": "no"},
                                "choices": [{
                                    "finish_reason": "stop",
                                    "message": {"role": "assistant", "content": model},
                                }],
                            }),
                        )
                    };
                    let answer = answer.to_string();
                    let _ = write!(
                        &stream,
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                         content-length: {}\r\nconnection: close\r\n\r\n{answer}",
                        answer.len()
                    );
                });
            }
        });
        base
    }

    async fn ask_fake(
        reply: fn(&str) -> (Duration, u16),
        patience: u64,
        give_up: u64,
    ) -> (Result<String, AgentError>, Option<String>) {
        let mut p =
            OpenRouterProvider::new("id", "OpenRouter", "", Some(&fake(reply)), Secret::new("k"))
                .unwrap();
        p.patience = Duration::from_millis(patience);
        p.give_up = Duration::from_millis(give_up);
        let request = ChatRequest {
            system: String::new(),
            messages: vec![super::super::Message::user("hi")],
            tools: vec![],
            max_tokens: 16,
        };
        let answer = p.chat(&request).await.map(|r| format!("{r:?}"));
        let preferred = p.rotation.lock().unwrap().preferred.clone();
        (answer, preferred)
    }

    /// For [`fake`]: close the connection instead of answering.
    const HANGS_UP: u16 = 0;
    const NEVER: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn a_stuck_model_does_not_hold_up_the_answer() {
        let (answer, preferred) = ask_fake(
            |m| if m == "slow" { (NEVER, 200) } else { (Duration::ZERO, 200) },
            200,
            20_000,
        )
        .await;
        assert!(answer.unwrap().contains("quick"));
        assert_eq!(preferred.as_deref(), Some("quick"), "and it is asked first next time");
    }

    #[tokio::test]
    async fn a_model_that_was_only_slow_still_counts() {
        // The second refuses for a reason that would end the turn by itself.
        let (answer, preferred) = ask_fake(
            |m| if m == "slow" { (Duration::from_millis(900), 200) } else { (Duration::ZERO, 401) },
            200,
            20_000,
        )
        .await;
        assert!(answer.unwrap().contains("slow"));
        assert_eq!(preferred.as_deref(), Some("slow"));
    }

    #[tokio::test]
    async fn waiting_ends_when_every_model_is_stuck() {
        let started = Instant::now();
        let (answer, _) = ask_fake(|_| (NEVER, 200), 100, 600).await;
        let e = answer.unwrap_err();
        assert!(matches!(e, AgentError::Api { status: 408, .. }), "{e}");
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[tokio::test]
    async fn a_lost_connection_moves_on_and_says_why_when_nobody_answers() {
        let (answer, _) = ask_fake(
            |m| (Duration::ZERO, if m == "slow" { HANGS_UP } else { 200 }),
            30_000,
            60_000,
        )
        .await;
        assert!(answer.unwrap().contains("quick"));

        let (answer, _) = ask_fake(|_| (Duration::ZERO, HANGS_UP), 30_000, 60_000).await;
        let e = answer.unwrap_err();
        assert!(matches!(e, AgentError::ConnectionLost { .. }), "{e}");
        assert!(!e.to_string().contains("error sending request"), "{e}");
    }

    #[tokio::test]
    async fn a_busy_model_still_moves_on_at_once() {
        let (answer, _) =
            ask_fake(|m| (Duration::ZERO, if m == "slow" { 429 } else { 200 }), 30_000, 60_000)
                .await;
        assert!(answer.unwrap().contains("quick"));
    }

    fn rate_limited(message: &str) -> AgentError {
        AgentError::RateLimited {
            provider: "OpenRouter".into(),
            retry_after_secs: None,
            message: Some(message.into()),
        }
    }

    #[test]
    fn the_model_that_worked_is_tried_first() {
        let list = vec!["a".to_string(), "b".into(), "c".into()];
        assert_eq!(order(list.clone(), Some("c")), ["c", "a", "b"]);
        // One that has since left the catalogue changes nothing.
        assert_eq!(order(list.clone(), Some("gone")), ["a", "b", "c"]);
        assert_eq!(order(list, None), ["a", "b", "c"]);
    }

    #[test]
    fn a_used_up_day_is_recognised_and_explained() {
        let e = rate_limited(
            "Rate limit exceeded: free-models-per-day. Add 10 credits to unlock 1000 free model \
             requests per day",
        );
        let detail = daily_limit_detail(&e).expect("a daily cap");
        assert!(detail.contains("midnight UTC"));
        assert!(detail.contains("free-models-per-day"));
    }

    #[test]
    fn a_busy_model_is_not_a_used_up_day() {
        let e = rate_limited("Rate limit exceeded: free-models-per-min.");
        assert!(daily_limit_detail(&e).is_none());
        assert!(worth_another_model(&e));
    }

    #[test]
    fn only_model_specific_failures_move_to_the_next_model() {
        let api = |status| AgentError::Api { provider: "p".into(), status, message: "m".into() };
        assert!(worth_another_model(&api(502)));
        assert!(worth_another_model(&api(404)));
        assert!(!worth_another_model(&api(400)));
        let gone = AgentError::Api {
            provider: "p".into(),
            status: 400,
            message: "qwen/qwen3.8-27b:free is not a valid model ID".into(),
        };
        assert!(withdrawn(&gone) && worth_another_model(&gone));
        assert!(!withdrawn(&api(400)));
        assert!(!worth_another_model(&AgentError::Unauthorized {
            provider: "p".into(),
            status: 401
        }));
        assert!(!worth_another_model(&AgentError::DailyLimit {
            provider: "p".into(),
            detail: "d".into()
        }));
    }

    /// Reaches openrouter.ai. `cargo test -p aim-agent -- --ignored openrouter`
    #[tokio::test]
    #[ignore = "reaches openrouter.ai"]
    async fn live_the_catalogue_offers_free_models_and_a_bad_key_is_named() {
        let p = OpenRouterProvider::new(
            "id",
            "OpenRouter",
            AUTO_FREE,
            None,
            Secret::new("sk-or-not-a-key"),
        )
        .unwrap();
        let catalogue = p.catalogue().await.expect("the public model list");
        assert!(!catalogue.is_empty(), "no free tool-capable models listed");

        let request = ChatRequest {
            system: "Say hi.".into(),
            messages: vec![super::super::Message::user("hi")],
            tools: vec![],
            max_tokens: 16,
        };
        match p.chat(&request).await {
            Err(AgentError::Unauthorized { status: 401, .. }) => {}
            other => panic!("expected the key to be rejected, got {other:?}"),
        }
    }

    #[test]
    fn an_empty_model_means_automatic() {
        let p = OpenRouterProvider::new("id", "OpenRouter", "  ", None, Secret::new("k")).unwrap();
        assert_eq!(p.model(), AUTO_FREE);
    }
}
