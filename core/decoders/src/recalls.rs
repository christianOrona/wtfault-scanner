//! Safety recalls for a make, model and model year, from NHTSA's recall service.
//!
//! Nothing here fetches anything: it works out what to ask and reads the
//! answer. The question names a make, a model and a year, and never a VIN, so
//! the answer is about every car like this one. Whether this one was already
//! repaired is something only NHTSA's own VIN check or a dealer can say.

use aim_types::{AimError, AimResult, ErrorCode};
use serde::{Deserialize, Serialize};

/// One recall campaign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recall {
    /// NHTSA's campaign number, e.g. `19V808000`.
    pub campaign: String,
    /// The part of the vehicle it is about, as NHTSA files it.
    pub component: String,
    /// What is wrong.
    pub summary: String,
    /// What it can lead to.
    pub consequence: String,
    /// What the maker does about it.
    pub remedy: String,
    /// When it was reported, as `YYYY-MM-DD`.
    pub reported: Option<String>,
    /// NHTSA says not to drive an affected vehicle until it is repaired.
    pub do_not_drive: bool,
    /// NHTSA says to park an affected vehicle outside, away from buildings.
    pub park_outside: bool,
}

/// The request for one make, model and model year.
pub fn recalls_url(_make: &str, _model: &str, _year: u16) -> AimResult<String> {
    todo!()
}

/// The names NHTSA may file a model under, the model's own name first.
pub fn names_to_ask(_make: &str, _model: &str) -> Vec<String> {
    todo!()
}

/// Read one reply.
pub fn parse_recalls(_json: &str) -> AimResult<Vec<Recall>> {
    Err(AimError::new(ErrorCode::DecoderInputInvalid, "not written"))
}

/// Several replies as one list: each campaign once, the most urgent first.
pub fn merge(_lists: Vec<Vec<Recall>>) -> Vec<Recall> {
    todo!()
}
