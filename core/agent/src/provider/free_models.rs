//! Which of OpenRouter's free models the agent can use.
//!
//! OpenRouter's catalogue changes weekly: free models arrive, get busy, and are
//! withdrawn. This reads its public model list and keeps the ones that cost
//! nothing, can call the app's tools, and have room for an inspection, newest
//! first — newer models are, as a rule, the stronger ones.

use serde_json::Value;

/// One free model the agent could use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeModel {
    /// The model identifier, e.g. "qwen/qwen3.8-27b:free"
    pub id: String,
    /// The human-readable name of the model, or the id when missing
    pub name: String,
    /// The context window size in tokens
    pub context_length: u64,
    /// Unix timestamp when the model was created, 0 when missing
    pub created: i64,
}

/// Smallest context window worth trying: the agent's prompt plus a few tool results.
pub const MIN_CONTEXT: u64 = 65_536;

/// Parse the body of OpenRouter's `GET /api/v1/models` and return the models the agent can use for free, best first.
pub fn free_tool_models(body: &str) -> Result<Vec<FreeModel>, serde_json::Error> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    free_tool_models_on(body, now.div_euclid(86_400))
}

/// [`free_tool_models`] as of `today`, in days since 1970-01-01 (UTC).
///
/// A model with an `expiration_date` is one OpenRouter has scheduled for
/// withdrawal. It still answers until then, so it is kept while the date is
/// ahead and dropped from the day itself, when it may vanish mid-inspection.
/// A date that cannot be read is treated as passed.
pub fn free_tool_models_on(body: &str, today: i64) -> Result<Vec<FreeModel>, serde_json::Error> {
    let parsed: Value = serde_json::from_str(body)?;

    let data = match parsed.get("data") {
        Some(Value::Array(arr)) => arr,
        _ => return Ok(Vec::new()),
    };

    let mut models = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for item in data {
        if !item.is_object() {
            continue;
        }

        // Check id
        let id = match item.get("id") {
            Some(Value::String(s)) => s,
            _ => continue,
        };

        // Skip duplicates
        if !seen_ids.insert(id) {
            continue;
        }

        // Skip openrouter/ models
        if id.starts_with("openrouter/") {
            continue;
        }

        // Check pricing
        let pricing = match item.get("pricing") {
            Some(Value::Object(p)) => p,
            _ => continue,
        };

        let prompt_price = match pricing.get("prompt") {
            Some(Value::String(s)) => s.parse::<f64>().ok(),
            Some(Value::Number(n)) => n.as_f64(),
            _ => None,
        };

        let completion_price = match pricing.get("completion") {
            Some(Value::String(s)) => s.parse::<f64>().ok(),
            Some(Value::Number(n)) => n.as_f64(),
            _ => None,
        };

        if prompt_price != Some(0.0) || completion_price != Some(0.0) {
            continue;
        }

        // Check supported_parameters
        let supported_params = match item.get("supported_parameters") {
            Some(Value::Array(arr)) => arr,
            _ => continue,
        };

        if !supported_params.iter().any(|p| p.as_str() == Some("tools")) {
            continue;
        }

        // Check output_modalities
        if let Some(Value::Array(modalities)) =
            item.get("architecture").and_then(|a| a.get("output_modalities"))
        {
            if !modalities.iter().any(|m| m.as_str() == Some("text")) {
                continue;
            }
        }

        // Check context_length
        let context_length = match item.get("context_length") {
            Some(Value::Number(n)) => n.as_u64(),
            _ => None,
        };

        let context_length = match context_length {
            Some(cl) if cl >= MIN_CONTEXT => cl,
            _ => continue,
        };

        // Check expiration_date: absent or null means no withdrawal planned.
        match item.get("expiration_date") {
            None | Some(Value::Null) => {}
            Some(Value::String(date)) if day_of(date).is_some_and(|d| d > today) => {}
            Some(_) => continue,
        }

        // Get created timestamp
        let created = match item.get("created") {
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
            _ => 0,
        };

        // Get name or fall back to id
        let name = match item.get("name") {
            Some(Value::String(s)) => s.clone(),
            _ => id.clone(),
        };

        models.push(FreeModel { id: id.clone(), name, context_length, created });
    }

    // Sort by created desc, then context_length desc, then id asc
    models.sort_by(|a, b| {
        b.created
            .cmp(&a.created)
            .then_with(|| b.context_length.cmp(&a.context_length))
            .then_with(|| a.id.cmp(&b.id))
    });

    Ok(models)
}

/// Which models in the same list accept an image, by id.
///
/// Every model, not only the free ones: a person may have picked a paid one. A
/// model the list says nothing about is left out rather than guessed at.
pub fn image_input(body: &str) -> std::collections::HashMap<String, bool> {
    let parsed: Value = serde_json::from_str(body).unwrap_or_default();
    let models = parsed["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    models
        .iter()
        .filter_map(|m| {
            let takes = m["architecture"]["input_modalities"].as_array()?;
            Some((m["id"].as_str()?.to_string(), takes.iter().any(|t| t == "image")))
        })
        .collect()
}

/// Days since 1970-01-01 of a date written `YYYY-MM-DD`, with or without a
/// time after it.
fn day_of(date: &str) -> Option<i64> {
    let ymd = date.get(..10)?;
    let mut parts = ymd.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || ymd.as_bytes()[4] != b'-' {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paid_models_excluded() {
        let json = r#"{"data":[{"id":"openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0.01","completion":"0.03"},"context_length":100000,"supported_parameters":["tools"]}]}"#;
        assert_eq!(free_tool_models(json).unwrap(), Vec::<FreeModel>::new());
    }

    #[test]
    fn test_models_without_tools_excluded() {
        let json = r#"{"data":[{"id":"openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["max_tokens"]}]}"#;
        assert_eq!(free_tool_models(json).unwrap(), Vec::<FreeModel>::new());
    }

    #[test]
    fn test_image_only_output_excluded() {
        let json = r#"{"data":[{"id":"openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools"],"architecture":{"output_modalities":["image"]}}]}"#;
        assert_eq!(free_tool_models(json).unwrap(), Vec::<FreeModel>::new());
    }

    #[test]
    fn test_small_context_excluded() {
        let json = r#"{"data":[{"id":"openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0","completion":"0"},"context_length":1000,"supported_parameters":["tools"]}]}"#;
        assert_eq!(free_tool_models(json).unwrap(), Vec::<FreeModel>::new());
    }

    #[test]
    fn test_expiring_model_excluded() {
        let json = r#"{"data":[{"id":"openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools"],"expiration_date":"2023-12-31T23:59:59Z"}]}"#;
        assert_eq!(free_tool_models(json).unwrap(), Vec::<FreeModel>::new());
    }

    #[test]
    fn a_model_scheduled_for_withdrawal_is_kept_until_the_day() {
        let model = |date: &str| {
            format!(
                r#"{{"data":[{{"id":"m","pricing":{{"prompt":"0","completion":"0"}},"context_length":100000,"supported_parameters":["tools"],"expiration_date":{date}}}]}}"#
            )
        };
        let today = day_of("2026-11-30").unwrap();
        let kept = |date: &str| free_tool_models_on(&model(date), today).unwrap().len() == 1;
        assert!(kept(r#""2026-12-15""#), "two weeks left: still answering");
        assert!(kept(r#""2026-12-01T00:00:00Z""#));
        assert!(!kept(r#""2026-11-30""#), "the day itself: it may go mid-inspection");
        assert!(!kept(r#""2026-11-02""#));
        assert!(!kept(r#""soon""#), "unreadable counts as passed");
        assert!(!kept("1798675200"), "a number is not a date this reads");
        assert!(kept("null"));
    }

    #[test]
    fn dates_count_days_from_1970() {
        assert_eq!(day_of("1970-01-01"), Some(0));
        assert_eq!(day_of("2000-03-01"), Some(11_017));
        assert_eq!(day_of("2026-11-30T12:00:00Z"), Some(20_787));
        assert_eq!(day_of("2026-13-01"), None);
        assert_eq!(day_of("26-11-30"), None);
    }

    #[test]
    fn test_openrouter_prefix_excluded() {
        let json = r#"{"data":[{"id":"openrouter/openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools"]}]}"#;
        assert_eq!(free_tool_models(json).unwrap(), Vec::<FreeModel>::new());
    }

    #[test]
    fn test_duplicate_ids_excluded() {
        let json = r#"{"data":[{"id":"openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools"]},{"id":"openai/gpt-4","name":"GPT-4 Duplicate","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools"]}]}"#;
        let result = free_tool_models(json).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, "openai/gpt-4");
    }

    #[test]
    fn test_ordering() {
        let json = r#"{"data":[
            {"id":"model3","name":"Model 3","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools"],"created":100},
            {"id":"model0","name":"Model 0","pricing":{"prompt":"0","completion":"0"},"context_length":300000,"supported_parameters":["tools"],"created":200},
            {"id":"model1","name":"Model 1","pricing":{"prompt":"0","completion":"0"},"context_length":200000,"supported_parameters":["tools"],"created":200},
            {"id":"model2","name":"Model 2","pricing":{"prompt":"0","completion":"0"},"context_length":200000,"supported_parameters":["tools"],"created":200}
        ]}"#;
        let ids: Vec<_> = free_tool_models(json).unwrap().into_iter().map(|m| m.id).collect();
        // Newest first; equal age falls back to the larger context, then the id.
        assert_eq!(ids, ["model0", "model1", "model2", "model3"]);
    }

    #[test]
    fn test_zero_pricing_formats() {
        let json = r#"{"data":[
            {"id":"model1","name":"Model 1","pricing":{"prompt":"0.0","completion":"0.0"},"context_length":100000,"supported_parameters":["tools"]},
            {"id":"model2","name":"Model 2","pricing":{"prompt":0,"completion":0},"context_length":100000,"supported_parameters":["tools"]}
        ]}"#;
        let result = free_tool_models(json).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].id, "model1");
        assert_eq!(result[1].id, "model2");
    }

    #[test]
    fn test_invalid_json_returns_error() {
        let json = r#"{"data":[{"id":"openai/gpt-4","name":"GPT-4","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools"]}"#;
        assert!(free_tool_models(json).is_err());
    }

    #[test]
    fn test_empty_object_returns_empty_vec() {
        let json = r#"{}"#;
        assert_eq!(free_tool_models(json).unwrap(), Vec::<FreeModel>::new());
    }
}

/// Against OpenRouter's real reply, trimmed: every free model it listed on the
/// day, and a few paid ones.
#[cfg(test)]
mod recorded {
    use super::*;

    const BODY: &str = include_str!("../../tests/fixtures/openrouter-models-2026-09-28.json");

    #[test]
    fn the_real_catalogue_yields_free_tool_capable_models() {
        let models = free_tool_models(BODY).unwrap();
        // 17 free models could call tools that day; the stricter context and
        // expiry rules here may drop a few, but never all of them.
        assert!(models.len() >= 10, "only {} survived", models.len());
        assert!(models.len() <= 17);
        assert!(models.iter().all(|m| m.context_length >= MIN_CONTEXT));
        assert!(models.windows(2).all(|w| w[0].created >= w[1].created));
    }
}
