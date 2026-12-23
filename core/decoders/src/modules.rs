//! What kind of module a manufacturer part number names.
//!
//! Most modules on a Ford or a Honda never answer the standard name identifier
//! (F197), so a module found by address stays "Module at 72E". They do report
//! a part number, and part of a manufacturer's part number says what the part
//! is. This turns that into a name, only for the bases listed in each
//! manufacturer's `vehicle-profiles/<maker>/modules.yaml`, and leaves every
//! other module named by its address.
//!
//! A manufacturer is data, not code: its file says which makes it covers,
//! which identifiers carry its part numbers, and what shape they have. Adding
//! one adds a file to [`EMBEDDED`].

use aim_types::{AimError, AimResult, ErrorCode};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Each embedded table, with the path it is cited by.
const EMBEDDED: &[(&str, &str)] = &[
    (
        "vehicle-profiles/ford/modules.yaml",
        include_str!("../../../vehicle-profiles/ford/modules.yaml"),
    ),
    (
        "vehicle-profiles/honda/modules.yaml",
        include_str!("../../../vehicle-profiles/honda/modules.yaml"),
    ),
];

#[derive(Debug, Clone, Deserialize)]
struct ModuleDef {
    base: String,
    name: String,
    #[allow(dead_code)]
    measured: String,
}

#[derive(Debug, Clone, Deserialize)]
struct PartNumberShape {
    identifiers: Vec<String>,
    groups: Vec<usize>,
    base: usize,
}

#[derive(Debug, Deserialize)]
struct ModuleFile {
    maker: String,
    makes: Vec<String>,
    part_number: PartNumberShape,
    modules: Vec<ModuleDef>,
}

/// One manufacturer's module names by part-number base.
#[derive(Debug, Clone)]
pub struct ModuleMap {
    maker: String,
    makes: Vec<String>,
    path: String,
    identifiers: Vec<u16>,
    groups: Vec<usize>,
    base_group: usize,
    by_base: BTreeMap<String, String>,
}

impl ModuleMap {
    fn parse(path: &str, src: &str) -> AimResult<ModuleMap> {
        let invalid = |e: String| {
            AimError::new(ErrorCode::DecoderInputInvalid, format!("{path} is not valid: {e}"))
        };
        let file: ModuleFile = serde_yaml_ng::from_str(src).map_err(|e| invalid(e.to_string()))?;
        let shape = file.part_number;
        if shape.base == 0 || shape.base > shape.groups.len() {
            return Err(invalid(format!(
                "part_number.base is {} and there are {} groups",
                shape.base,
                shape.groups.len()
            )));
        }
        let identifiers = shape
            .identifiers
            .iter()
            .map(|id| {
                u16::from_str_radix(id, 16)
                    .map_err(|_| invalid(format!("identifier {id:?} is not a hex identifier")))
            })
            .collect::<AimResult<Vec<u16>>>()?;
        Ok(ModuleMap {
            maker: file.maker,
            makes: file.makes,
            path: path.to_string(),
            identifiers,
            groups: shape.groups,
            base_group: shape.base - 1,
            by_base: file.modules.into_iter().map(|m| (m.base, m.name)).collect(),
        })
    }

    /// The manufacturer, as a person would say it: "Ford", "Honda".
    pub fn maker(&self) -> &str {
        &self.maker
    }

    /// Where the table lives in the repository, for a finding to cite.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The identifiers this manufacturer's modules report a part number at,
    /// in the order to prefer them.
    pub fn identifiers(&self) -> &[u16] {
        &self.identifiers
    }

    /// Whether this table covers a make as the VIN or NHTSA reports it.
    pub fn covers(&self, make: &str) -> bool {
        self.makes.iter().any(|m| crate::catalog::makes_match(m, make))
    }

    /// The base of a part number, when it has this manufacturer's shape.
    ///
    /// Ford's `HC3A-12A650-JC` gives `12A650`; Honda's `57114-THR-A110` gives
    /// `57114`. Anything with the wrong number of groups, a group of the wrong
    /// length or a character that is not a letter or digit gives nothing.
    pub fn base<'a>(&self, part_number: &'a str) -> Option<&'a str> {
        let groups: Vec<&str> = part_number.trim().split('-').collect();
        let fits = groups.len() == self.groups.len()
            && groups.iter().zip(&self.groups).all(|(group, &len)| {
                !group.is_empty()
                    && (len == 0 || group.len() == len)
                    && group.chars().all(|c| c.is_ascii_alphanumeric())
            });
        fits.then(|| groups[self.base_group])
    }

    /// The module type a part number names, when its base is listed.
    pub fn name_for_part(&self, part_number: &str) -> Option<&str> {
        self.by_base.get(self.base(part_number)?).map(String::as_str)
    }
}

/// Module names by part-number base, one table per manufacturer.
#[derive(Debug, Clone, Default)]
pub struct ModuleNames {
    maps: Vec<ModuleMap>,
}

impl ModuleNames {
    /// Every manufacturer's table embedded in the binary.
    pub fn embedded() -> AimResult<ModuleNames> {
        let maps = EMBEDDED
            .iter()
            .map(|(path, src)| ModuleMap::parse(path, src))
            .collect::<AimResult<_>>()?;
        Ok(ModuleNames { maps })
    }

    /// The table for a make as the VIN or NHTSA reports it, if one covers it.
    pub fn for_make(&self, make: &str) -> Option<&ModuleMap> {
        self.maps.iter().find(|map| map.covers(make))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ford() -> ModuleMap {
        ModuleNames::embedded().unwrap().for_make("Ford").unwrap().clone()
    }

    fn honda() -> ModuleMap {
        ModuleNames::embedded().unwrap().for_make("Honda (US)").unwrap().clone()
    }

    #[test]
    fn a_listed_base_names_the_module() {
        let names = ford();
        // Part numbers read from a 2019 F-250 on 2026-09-28 (identifier F113).
        assert_eq!(names.name_for_part("HC3A-12A650-JC"), Some("Powertrain control module (PCM)"));
        assert_eq!(names.name_for_part("JU5T-14B476-AAR"), Some("Body control module (BCM)"));
        assert_eq!(names.name_for_part("KC3T-10849-PB"), Some("Instrument panel cluster (IPC)"));
        assert_eq!(names.name_for_part("KC3C-2C219-AA"), Some("Anti-lock brake module (ABS)"));
        // Read on 2026-12-21. This one reported C1001-78, and an inspection
        // that knew it only as 7B9 called that a serious chassis fault.
        assert_eq!(names.name_for_part("HC3T-19H423-DU"), Some("Parking camera module (IPMB)"));
        // One part at two addresses, left and right.
        assert_eq!(names.name_for_part("JC3T-14C689-AC"), Some("Blind spot radar module (SOD)"));
        assert_eq!(names.name_for_part("JC3T-14C689-BC"), Some("Blind spot radar module (SOD)"));
    }

    #[test]
    fn an_unlisted_or_malformed_part_names_nothing() {
        let names = ford();
        // On the F-250 at 7B2, and public lists do not settle what it is.
        assert_eq!(names.name_for_part("FL3T-19G468-AA"), None);
        assert_eq!(names.name_for_part("12A650"), None);
        assert_eq!(names.name_for_part("HC3A-12A650"), None);
        assert_eq!(names.name_for_part("HC3A-12A650-JC-X"), None);
        assert_eq!(names.name_for_part("SIM-BCM-14B476"), None);
    }

    #[test]
    fn the_ford_base_is_the_middle_part() {
        let names = ford();
        assert_eq!(names.base("HC3A-12A650-JC"), Some("12A650"));
        assert_eq!(names.base(" KC3T-10849-PB "), Some("10849"));
        assert_eq!(names.base("no-dashes"), None);
        assert_eq!(names.identifiers(), [0xF113, 0xF111]);
    }

    #[test]
    fn a_honda_part_number_names_the_module_by_its_first_group() {
        let names = honda();
        // Calibration identifications the owner's 2023 Odyssey reported
        // through service 09 on 2026-10-05.
        assert_eq!(names.name_for_part("37805-5MR-C120"), Some("Engine control module (PGM-FI)"));
        assert_eq!(
            names.name_for_part("28102-5MX-A200"),
            Some("Transmission control module (TCM)")
        );
        // Public part numbers for the Odyssey, from openpilot.
        assert_eq!(
            names.name_for_part("57114-THR-A110"),
            Some("Vehicle stability assist module (VSA)")
        );
        assert_eq!(names.name_for_part("38897-THR-A020"), Some("Gateway module"));
        assert_eq!(names.base("39990-THR-A030"), Some("39990"));
        assert_eq!(names.identifiers(), [0xF181]);
    }

    #[test]
    fn a_honda_base_at_two_addresses_or_of_the_wrong_shape_names_nothing() {
        let names = honda();
        // Public data has 36161 at both the radar and the camera.
        assert_eq!(names.name_for_part("36161-THR-A020"), None);
        // A Ford part number is not a Honda one, and the reverse.
        assert_eq!(names.name_for_part("HC3A-12A650-JC"), None);
        assert_eq!(ford().name_for_part("57114-THR-A110"), None);
        // openpilot marks modified firmware with a comma for the second dash.
        assert_eq!(names.name_for_part("39990-TVA,A150"), None);
        assert_eq!(names.name_for_part("57114-THR-A1100"), None);
    }

    #[test]
    fn each_make_finds_its_own_table_and_others_find_none() {
        let names = ModuleNames::embedded().unwrap();
        assert_eq!(names.for_make("FORD").map(ModuleMap::maker), Some("Ford"));
        assert_eq!(names.for_make("Honda (US)").map(ModuleMap::maker), Some("Honda"));
        assert_eq!(names.for_make("Acura").map(ModuleMap::maker), Some("Honda"));
        assert_eq!(names.for_make("Hondaro").map(ModuleMap::maker), None);
        assert!(names.for_make("Toyota").is_none());
        assert_eq!(names.for_make("Honda").unwrap().path(), "vehicle-profiles/honda/modules.yaml");
    }
}
