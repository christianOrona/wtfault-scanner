//! Safety recalls for a make, model and model year, from NHTSA's recall service.
//!
//! Nothing here fetches anything: it works out what to ask and reads the
//! answer. The question names a make, a model and a year, and never a VIN, so
//! the answer is about every car like this one. Whether this one was already
//! repaired is something only NHTSA's own VIN check or a dealer can say.

use aim_types::{AimError, AimResult, ErrorCode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
pub fn recalls_url(make: &str, model: &str, year: u16) -> AimResult<String> {
    let (make, model) = (make.trim(), model.trim());
    if make.is_empty() || model.is_empty() {
        return Err(AimError::new(
            ErrorCode::DecoderInputInvalid,
            "recalls are filed by make and model, and one of them is not known",
        ));
    }
    Ok(format!(
        "https://api.nhtsa.gov/recalls/recallsByVehicle?make={}&model={}&modelYear={year}",
        encode(make),
        encode(model)
    ))
}

fn encode(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

/// The names NHTSA may file a model under, the model's own name first.
///
/// The recall service does not use the names its own VIN decoder gives. A 2019
/// F-250 has four recalls under `F-250` and twelve others under `F-250 SD`
/// (2026-12-22). It answers a name it does not know with an error, not with an
/// empty list, so asking one too many costs nothing.
pub fn names_to_ask(make: &str, model: &str) -> Vec<String> {
    let model = model.trim();
    if model.is_empty() {
        return Vec::new();
    }
    let super_duty = make.trim().eq_ignore_ascii_case("ford")
        && ["F-250", "F-350", "F-450", "F-550"].iter().any(|m| m.eq_ignore_ascii_case(model));
    let mut names = vec![model.to_string()];
    if super_duty {
        names.push(format!("{model} SD"));
    }
    names
}

#[derive(Deserialize)]
struct Reply {
    results: Vec<Filed>,
}

/// One campaign as NHTSA files it. Every field can be missing or null.
#[derive(Deserialize)]
struct Filed {
    #[serde(rename = "NHTSACampaignNumber")]
    campaign: Option<String>,
    #[serde(rename = "Component")]
    component: Option<String>,
    #[serde(rename = "Summary")]
    summary: Option<String>,
    #[serde(rename = "Consequence")]
    consequence: Option<String>,
    #[serde(rename = "Remedy")]
    remedy: Option<String>,
    #[serde(rename = "ReportReceivedDate")]
    reported: Option<String>,
    #[serde(rename = "parkIt")]
    park_it: Option<bool>,
    #[serde(rename = "parkOutSide")]
    park_outside: Option<bool>,
}

fn text(field: Option<String>) -> String {
    field.map(|s| s.trim().to_string()).unwrap_or_default()
}

/// `12/11/2019`, which is the 12th of November, as `2019-11-12`.
fn iso_date(date: &str) -> Option<String> {
    let mut parts = date.trim().split('/');
    let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
    let shape = day.len() == 2 && month.len() == 2 && year.len() == 4 && parts.next().is_none();
    let real = (1..=31).contains(&day.parse::<u8>().ok()?)
        && (1..=12).contains(&month.parse::<u8>().ok()?)
        && year.parse::<u16>().is_ok();
    (shape && real).then(|| format!("{year}-{month}-{day}"))
}

/// Read one reply.
pub fn parse_recalls(json: &str) -> AimResult<Vec<Recall>> {
    let reply: Reply = serde_json::from_str(json).map_err(|e| {
        AimError::new(ErrorCode::DecoderInputInvalid, format!("not a recall reply: {e}"))
    })?;
    Ok(reply
        .results
        .into_iter()
        .map(|r| Recall {
            campaign: text(r.campaign),
            component: text(r.component),
            summary: text(r.summary),
            consequence: text(r.consequence),
            remedy: text(r.remedy),
            reported: r.reported.as_deref().and_then(iso_date),
            do_not_drive: r.park_it.unwrap_or(false),
            park_outside: r.park_outside.unwrap_or(false),
        })
        .filter(|r| !r.campaign.is_empty())
        .collect())
}

/// Several replies as one list: each campaign once, the most urgent first.
pub fn merge(lists: Vec<Vec<Recall>>) -> Vec<Recall> {
    let mut seen = BTreeSet::new();
    let mut all: Vec<Recall> =
        lists.into_iter().flatten().filter(|r| seen.insert(r.campaign.clone())).collect();
    // Dates are written so that they sort as text, and none sorts last.
    all.sort_by(|a, b| {
        (b.do_not_drive, b.park_outside, &b.reported).cmp(&(
            a.do_not_drive,
            a.park_outside,
            &a.reported,
        ))
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const F250: &str = include_str!("../tests/fixtures/recalls/ford-f-250-2019.json");
    const F250_SD: &str = include_str!("../tests/fixtures/recalls/ford-f-250-sd-2019.json");

    #[test]
    fn the_question_names_a_kind_of_vehicle_and_is_safe_in_a_url() {
        assert_eq!(
            recalls_url("Ford", " F-250 SD ", 2019).unwrap(),
            "https://api.nhtsa.gov/recalls/recallsByVehicle?make=Ford&model=F-250%20SD&modelYear=2019"
        );
        assert!(recalls_url("Ford", "x&y=z", 2019).unwrap().contains("model=x%26y%3Dz&"));
        assert!(recalls_url("Ford", "  ", 2019).is_err());
    }

    #[test]
    fn a_super_duty_is_asked_for_under_both_its_names() {
        assert_eq!(names_to_ask("FORD", "F-250"), ["F-250", "F-250 SD"]);
        assert_eq!(names_to_ask("Ford", "F-150"), ["F-150"]);
        assert_eq!(names_to_ask("Honda", "Odyssey"), ["Odyssey"]);
        assert!(names_to_ask("Honda", " ").is_empty());
    }

    #[test]
    fn a_recorded_reply_is_read() {
        let recalls = parse_recalls(F250_SD).unwrap();
        assert_eq!(recalls.len(), 4);
        assert_eq!(recalls[0].campaign, "19V808000");
        assert_eq!(recalls[0].component, "EXTERIOR LIGHTING:HEADLIGHTS");
        assert_eq!(recalls[0].reported.as_deref(), Some("2019-11-12"));
        assert!(recalls[0].summary.contains("Daytime Running Lights"));
        assert!(!recalls[0].do_not_drive);
    }

    #[test]
    fn a_reply_with_gaps_is_read_and_one_that_is_not_a_reply_is_refused() {
        assert!(parse_recalls(r#"{"Count":0,"results":[]}"#).unwrap().is_empty());
        let odd = r#"{"results":[
            {"NHTSACampaignNumber":"1","parkIt":true,"ReportReceivedDate":"2019-11-12","Summary":null},
            {"NHTSACampaignNumber":"2","ReportReceivedDate":"12/13/2019"},
            {"Summary":"no number"}]}"#;
        let recalls = parse_recalls(odd).unwrap();
        assert_eq!(recalls.len(), 2);
        assert!(recalls[0].do_not_drive);
        assert_eq!((&recalls[0].reported, &recalls[1].reported), (&None, &None));
        assert!(parse_recalls("not json").is_err());
        assert!(parse_recalls("{}").is_err());
    }

    #[test]
    fn the_most_urgent_comes_first_and_none_twice() {
        let r = |campaign: &str, reported: Option<&str>, park: bool| Recall {
            campaign: campaign.into(),
            component: String::new(),
            summary: String::new(),
            consequence: String::new(),
            remedy: String::new(),
            reported: reported.map(String::from),
            do_not_drive: park,
            park_outside: false,
        };
        let merged = merge(vec![
            vec![r("A", Some("2019-01-01"), false), r("B", Some("2023-01-01"), false)],
            vec![r("C", Some("2018-01-01"), true), r("D", None, false), r("B", None, false)],
        ]);
        let order: Vec<&str> = merged.iter().map(|r| r.campaign.as_str()).collect();
        assert_eq!(order, ["C", "B", "A", "D"]);

        let both = merge(vec![parse_recalls(F250).unwrap(), parse_recalls(F250_SD).unwrap()]);
        assert_eq!(both.len(), 8);
    }
}
