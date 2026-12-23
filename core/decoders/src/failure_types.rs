//! What the failure type byte of a three-byte trouble code says.
//!
//! The code itself is often the manufacturer's own and not in any catalogue
//! this build ships. The failure type after it mostly is not: `78` is
//! something out of adjustment on every make. Said beside a code with no
//! description, it is the difference between "a chassis fault" and "something
//! needs aligning".
//!
//! The table is data, in `vehicle-profiles/generic-obd/failure-types.yaml`.

use aim_types::{AimError, AimResult, ErrorCode};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
struct FailureTypeFile {
    failure_types: BTreeMap<String, String>,
}

/// Standard meanings of the failure type byte.
#[derive(Debug, Clone, Default)]
pub struct FailureTypes {
    by_byte: BTreeMap<u8, String>,
}

impl FailureTypes {
    /// The table embedded in the binary.
    pub fn standard() -> AimResult<FailureTypes> {
        FailureTypes::from_yaml(include_str!(
            "../../../vehicle-profiles/generic-obd/failure-types.yaml"
        ))
    }

    fn from_yaml(yaml: &str) -> AimResult<FailureTypes> {
        let invalid = |e: String| {
            AimError::new(
                ErrorCode::DecoderInputInvalid,
                format!("failure-types.yaml is not valid: {e}"),
            )
        };
        let file: FailureTypeFile =
            serde_yaml_ng::from_str(yaml).map_err(|e| invalid(e.to_string()))?;
        let by_byte = file
            .failure_types
            .into_iter()
            .map(|(hex, meaning)| {
                u8::from_str_radix(&hex, 16)
                    .map(|byte| (byte, meaning))
                    .map_err(|_| invalid(format!("{hex:?} is not a hex byte")))
            })
            .collect::<AimResult<_>>()?;
        Ok(FailureTypes { by_byte })
    }

    /// What a failure type means, or `None` for `00` (the module gave none), a
    /// reserved value and a manufacturer's own.
    pub fn meaning(&self, byte: u8) -> Option<&str> {
        self.by_byte.get(&byte).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_types_a_real_truck_reported_have_a_meaning() {
        let types = FailureTypes::standard().unwrap();
        // Read from a 2019 F-250 on 2026-12-21: C1001-78, U3000-49, B1471-13,
        // B1C09-11 and B10AD-08.
        assert_eq!(types.meaning(0x78), Some("alignment or adjustment incorrect"));
        assert_eq!(types.meaning(0x49), Some("internal electronic fault in the module"));
        assert!(types.meaning(0x13).unwrap().starts_with("circuit open"));
        assert_eq!(types.meaning(0x11), Some("circuit shorted to ground"));
        assert_eq!(types.meaning(0x08), Some("fault in a message from another module"));
    }

    #[test]
    fn no_type_a_reserved_one_and_a_makers_own_say_nothing() {
        let types = FailureTypes::standard().unwrap();
        for byte in [0x00, 0x10, 0x5F, 0x99, 0xF0, 0xFF] {
            assert_eq!(types.meaning(byte), None, "{byte:02X}");
        }
    }

    #[test]
    fn a_key_that_is_not_a_hex_byte_is_refused() {
        assert!(FailureTypes::from_yaml("failure_types: { \"7G\": \"x\" }").is_err());
        assert!(FailureTypes::from_yaml("failure_types: { \"178\": \"x\" }").is_err());
    }
}
