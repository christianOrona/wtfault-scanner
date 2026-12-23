//! Asking NHTSA vPIC what kind of vehicle is connected (#55).
//!
//! The service never fetches anything itself. It says what to ask
//! ([`DiagnosticService::vpic_request`]), whoever was asked to look the vehicle
//! up hands the reply back ([`DiagnosticService::record_vpic_reply`]), and from
//! then on the cached reply is ranked into the vehicle's identity on every visit.

use crate::identity::VehicleIdentity;
use crate::service::DiagnosticService;
use aim_decoders::{parse_decode_vin_values, vpic::decode_vin_values_url, VpicDecode};
use aim_session::{SessionStore, StoredVpicReply};
use aim_types::{AimError, AimResult, ErrorCode};

impl DiagnosticService {
    /// The vPIC request for the connected vehicle's VIN.
    ///
    /// Fails when no single VIN is established: there is nothing to ask about.
    pub fn vpic_request(&self) -> AimResult<String> {
        let identity = self.identity();
        let vin = identity.settled("vin").ok_or_else(|| {
            AimError::new(
                ErrorCode::PreconditionFailed,
                "no single VIN has been established for the connected vehicle, so there is nothing to look up".to_string(),
            )
        })?;
        decode_vin_values_url(vin)
    }

    /// The vPIC reply already held for the connected vehicle, when there is one.
    pub fn cached_vpic(&self) -> Option<StoredVpicReply> {
        let identity = self.identity();
        let vin = identity.settled("vin")?;
        self.store().vpic_reply(vin).ok().flatten()
    }

    /// The name a person knows the connected vehicle by.
    ///
    /// The looked-up make and model when there are any. Until then what the VIN
    /// alone gives, which is the manufacturer and the year.
    pub fn vehicle_name(&self) -> Option<VehicleName> {
        let vehicle = self.vehicle()?;
        let decode = vehicle
            .vin
            .as_deref()
            .and_then(|vin| self.store().vpic_reply(vin).ok().flatten())
            .and_then(|r| parse_decode_vin_values(&r.body).ok());
        Some(VehicleName::new(vehicle, decode.as_ref()))
    }

    /// Keep a vPIC reply for the connected vehicle and return what it decodes to.
    ///
    /// A reply that does not parse is refused and nothing is kept.
    pub fn record_vpic_reply(&mut self, body: &str, source_url: &str) -> AimResult<VpicDecode> {
        let identity = self.identity();
        let vin = identity.settled("vin").ok_or_else(|| {
            AimError::new(
                ErrorCode::PreconditionFailed,
                "no single VIN has been established for the connected vehicle, so there is nothing to keep the reply against".to_string(),
            )
        })?.to_string();
        let decode = parse_decode_vin_values(body)?;
        self.store().store_vpic_reply(&vin, source_url, body)?;
        Ok(decode)
    }
}

/// What to call a vehicle on a screen, in a heading and in a shared picture.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VehicleName {
    /// Year, make and model, as far as they are known.
    pub text: String,
    /// Engine, fuel and driven wheels, when they were looked up.
    pub detail: Option<String>,
    /// Make as people write it.
    pub make: Option<String>,
    /// Model.
    pub model: Option<String>,
    /// Model year.
    pub year: Option<u16>,
    /// The body, as NHTSA files it.
    pub body: Option<String>,
    /// Whether the make and model come from a lookup.
    pub looked_up: bool,
}

impl VehicleName {
    /// The name of a recorded vehicle, with its looked-up details when held.
    pub fn new(vehicle: &aim_types::Vehicle, decode: Option<&VpicDecode>) -> VehicleName {
        let make = match decode.and_then(|d| d.make.as_deref()) {
            Some(m) => Some(aim_decoders::vpic::make_name(m)),
            // "Ford Motor Company (US, truck)": the brackets are about the VIN.
            None => vehicle
                .make
                .as_deref()
                .and_then(|m| m.split(" (").next())
                .map(|m| m.trim().to_string()),
        };
        let model = decode.and_then(|d| d.model.clone()).or_else(|| vehicle.model.clone());
        let year = decode.and_then(|d| d.model_year).or(vehicle.year);
        let text = [year.map(|y| y.to_string()), make.clone(), model.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let detail = decode
            .map(|d| {
                [&d.engine, &d.fuel, &d.drive]
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty());
        VehicleName {
            text: if text.is_empty() { String::from("Your car") } else { text },
            detail,
            make,
            model,
            year,
            body: decode.and_then(|d| d.body.clone()),
            looked_up: decode.is_some_and(|d| d.make.is_some() && d.model.is_some()),
        }
    }
}

/// Rank the vPIC reply cached for the identity's VIN into the identity.
///
/// Silent when there is no settled VIN, no cached reply, or a reply that no
/// longer parses: a lookup adds evidence and never takes any away.
pub(crate) fn merge_cached_vpic(identity: &mut VehicleIdentity, store: &SessionStore) {
    let Some(vin) = identity.settled("vin").map(str::to_string) else { return };
    if let Ok(Some(reply)) = store.vpic_reply(&vin) {
        if let Ok(decode) = parse_decode_vin_values(&reply.body) {
            identity.record_vpic(&decode);
        }
    }
}
