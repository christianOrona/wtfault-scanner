//! The Garage: every car this app has met, and the Live dashboard kept for each.
//!
//! Every car was already kept apart in the database, by VIN, with its sessions
//! and what was learned about it. Nothing showed that, so connecting a second
//! car looked like the first had been forgotten. These routes are the view of
//! it: list the cars, let the owner name one, and let them say which car a
//! visit was when the car could not say so itself.
//!
//! The dashboard layout lives here too because it is per car, and because the
//! Android Auto screen reads it over this API. A layout kept in the browser's
//! storage would be invisible to it.

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use aim_types::{AimError, VehicleId};
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

/// Most tiles a layout may hold. A phone shows about eight at once and the car
/// screen six; two dozen is room for arranging without being a dumping ground.
pub const MAX_TILES: usize = 24;

/// `GET /api/v1/garage`
///
/// Every car with at least one visit, last seen first, and which one is
/// connected now. Where the car named only its maker and year, a cached vPIC
/// reply (fetched earlier, on request) fills in the model; nothing is fetched
/// here.
pub async fn garage(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let entries = state.store.garage().map_err(ApiError::from)?;
    // Without waiting: a checkup can hold the car for minutes, and this list is
    // on screen meanwhile. The last snapshot says the same thing.
    let current =
        match state.peek_service_now(|s| s.vehicle().map(|v| v.id.as_str().to_string())).await {
            Ok(connected) => connected.flatten(),
            Err(_) => state
                .last_adapter
                .lock()
                .ok()
                .and_then(|slot| slot.as_ref()?["vehicle"]["id"].as_str().map(String::from)),
        };

    let cars = entries
        .into_iter()
        .map(|e| {
            let decoded = e
                .vehicle
                .vin
                .as_deref()
                .and_then(|vin| state.store.vpic_reply(vin).ok().flatten())
                .and_then(|r| aim_decoders::vpic::parse_decode_vin_values(&r.body).ok());
            let make =
                e.vehicle.make.clone().or_else(|| decoded.as_ref().and_then(|d| d.make.clone()));
            let model =
                e.vehicle.model.clone().or_else(|| decoded.as_ref().and_then(|d| d.model.clone()));
            let year = e.vehicle.year.or_else(|| decoded.as_ref().and_then(|d| d.model_year));
            json!({
                "id": e.vehicle.id.as_str(),
                "vin": e.vehicle.vin,
                "nickname": e.nickname,
                "make": make,
                "model": model,
                "year": year,
                "engine": e.vehicle.engine,
                "first_seen": e.first_seen,
                "last_seen": e.last_seen,
                "session_count": e.session_count,
                "latest_codes": e.latest_codes,
                "finding_count": e.finding_count,
                "connected": current.as_deref() == Some(e.vehicle.id.as_str()),
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({ "cars": cars, "current_vehicle_id": current })))
}

/// Body of `PATCH /api/v1/garage/{id}`.
#[derive(Debug, Deserialize)]
pub struct RenameBody {
    /// The new name; null or blank clears it.
    #[serde(default)]
    pub nickname: Option<String>,
}

/// `PATCH /api/v1/garage/{id}`: name a car, or clear its name.
pub async fn rename(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RenameBody>,
) -> ApiResult<Json<Value>> {
    if body.nickname.as_deref().is_some_and(|n| n.trim().chars().count() > 60) {
        return Err(AimError::bad_request("a car's name can be at most 60 characters").into());
    }
    state
        .store
        .set_nickname(&VehicleId::from_string(id.clone()), body.nickname.as_deref())
        .map_err(ApiError::from)?;
    Ok(Json(
        json!({ "id": id, "nickname": body.nickname.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) }),
    ))
}

/// Body of `POST /api/v1/garage/{id}/merge`.
#[derive(Debug, Deserialize)]
pub struct MergeBody {
    /// The car the visits belong to.
    pub into: String,
}

/// `POST /api/v1/garage/{id}/merge`: "that visit was my truck".
///
/// Only a car that gave no VIN can be folded into another; the store refuses
/// the rest and says why.
pub async fn merge(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<MergeBody>,
) -> ApiResult<Json<Value>> {
    state
        .store
        .merge_vehicle(
            &VehicleId::from_string(id.clone()),
            &VehicleId::from_string(body.into.clone()),
        )
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "merged": id, "into": body.into })))
}

/// Query of `GET /api/v1/dashboard`.
#[derive(Debug, Deserialize)]
pub struct DashboardQuery {
    /// The car's VIN. Absent for a car that gave none.
    #[serde(default)]
    pub vin: Option<String>,
}

/// Body of `PUT /api/v1/dashboard`.
#[derive(Debug, Deserialize)]
pub struct DashboardBody {
    /// The car's VIN. Absent for a car that gave none.
    #[serde(default)]
    pub vin: Option<String>,
    /// The tiles, in order. Each is an object with at least a `signal`.
    pub tiles: Value,
    #[serde(default)]
    /// Name of the layout shown on the phone.
    pub active: Option<String>,
    #[serde(default)]
    /// Named layouts, stored together with the current tiles.
    pub presets: Option<std::collections::BTreeMap<String, Value>>,
}

/// Which row a car's layout is kept in: its VIN, or one shared row for cars
/// that gave none.
pub fn dashboard_key(vin: Option<&str>) -> String {
    match vin.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => v.to_ascii_uppercase(),
        None => "default".to_string(),
    }
}

/// Check a layout before it is stored: an array of at most [`MAX_TILES`]
/// objects, each naming its signal.
pub fn validate_tiles(tiles: &Value) -> Result<(), AimError> {
    let list = tiles.as_array().ok_or_else(|| AimError::bad_request("tiles must be a list"))?;
    if list.len() > MAX_TILES {
        return Err(AimError::bad_request(format!(
            "a dashboard holds at most {MAX_TILES} tiles, got {}",
            list.len()
        )));
    }
    for (i, tile) in list.iter().enumerate() {
        let signal = tile.get("signal").and_then(Value::as_str).unwrap_or("");
        if signal.trim().is_empty() {
            return Err(AimError::bad_request(format!("tile {} names no signal", i + 1)));
        }
    }
    Ok(())
}

/// `GET /api/v1/dashboard?vin=…`: the layout for one car; an empty list when
/// none was saved, which the screen reads as "pick for me".
pub async fn dashboard(
    State(state): State<AppState>,
    Query(q): Query<DashboardQuery>,
) -> ApiResult<Json<Value>> {
    let key = dashboard_key(q.vin.as_deref());
    let saved = state.store.dashboard_layout(&key).map_err(ApiError::from)?;
    Ok(Json(layout_response(&key, saved.as_deref())))
}

// Earlier databases store a bare array. Keep accepting legacy writers without
// losing named layouts when they update the active tile list.
fn layout_response(key: &str, text: Option<&str>) -> Value {
    let saved = text.and_then(|s| serde_json::from_str::<Value>(s).ok());
    match saved {
        Some(mut object @ Value::Object(_)) if object["tiles"].is_array() => {
            object["vehicle_key"] = json!(key);
            object
        }
        Some(list @ Value::Array(_)) => json!({"vehicle_key":key, "tiles":list}),
        _ => json!({"vehicle_key":key, "tiles":[]}),
    }
}

/// PUT /api/v1/dashboard saves all presets together in the existing per-car row.
pub async fn save_dashboard(
    State(state): State<AppState>,
    Json(body): Json<DashboardBody>,
) -> ApiResult<Json<Value>> {
    validate_tiles(&body.tiles)?;
    let key = dashboard_key(body.vin.as_deref());
    let saved = state.store.dashboard_layout(&key).map_err(ApiError::from)?;
    let mut layout = layout_response(&key, saved.as_deref());
    if let Some(presets) = body.presets {
        if presets.len() > 12 || !body.active.as_ref().is_some_and(|a| presets.contains_key(a)) {
            return Err(
                AimError::bad_request("Choose an active dashboard from up to 12 presets").into()
            );
        }
        for (name, tiles) in &presets {
            if name.trim().is_empty()
                || name.chars().count() > 32
                || name.chars().any(char::is_control)
            {
                return Err(AimError::bad_request("Invalid dashboard name").into());
            }
            validate_tiles(tiles)?;
        }
        layout["active"] = json!(body.active);
        layout["presets"] = json!(presets);
    }
    if let Some(active) =
        layout["active"].as_str().filter(|_| layout["presets"].is_object()).map(str::to_owned)
    {
        layout["presets"][active] = body.tiles.clone();
    }
    layout["tiles"] = body.tiles;
    state.store.set_dashboard_layout(&key, &layout.to_string()).map_err(ApiError::from)?;
    Ok(Json(layout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_kept_per_vin_and_shared_by_cars_without_one() {
        assert_eq!(dashboard_key(Some(" 1ft7w2bt7kef78036 ")), "1FT7W2BT7KEF78036");
        assert_eq!(dashboard_key(Some("  ")), "default");
        assert_eq!(dashboard_key(None), "default");
    }

    #[test]
    fn a_layout_must_be_a_short_list_of_tiles_that_name_a_signal() {
        assert!(validate_tiles(
            &json!([{ "signal": "rpm" }, { "signal": "coolant_temp", "car": true }])
        )
        .is_ok());
        assert!(validate_tiles(&json!([])).is_ok());
        assert!(validate_tiles(&json!({ "signal": "rpm" })).is_err(), "not a list");
        assert!(validate_tiles(&json!([{ "style": "bar" }])).is_err(), "no signal");
        assert!(validate_tiles(&json!([{ "signal": " " }])).is_err(), "blank signal");
        let many =
            (0..=MAX_TILES).map(|i| json!({ "signal": format!("s{i}") })).collect::<Vec<_>>();
        assert!(validate_tiles(&Value::Array(many)).is_err(), "too many");
    }
}
