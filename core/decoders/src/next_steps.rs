//! What a person can do about a fault, by how the part failed.
//!
//! The advice is data, in `vehicle-profiles/generic-obd/next-steps.yaml`, and
//! the file says what may and may not be written in it.

use aim_types::{AimError, AimResult, ErrorCode};
use serde::{Deserialize, Serialize};

/// What a kind of failure means and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advice {
    /// What it means, in a sentence or two.
    pub means: String,
    /// Things to do, in order.
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Group {
    failure_types: Vec<String>,
    means: String,
    steps: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct NotNow {
    means: String,
    step: String,
}

#[derive(Debug, Clone, Deserialize)]
struct NextStepsFile {
    groups: Vec<Group>,
    default: Advice,
    not_now: NotNow,
    warning_light: String,
    safety: String,
}

/// The advice for every kind of failure.
#[derive(Debug, Clone)]
pub struct NextSteps {
    groups: Vec<(Vec<(u8, u8)>, Advice)>,
    default: Advice,
    not_now: NotNow,
    warning_light: String,
    safety: String,
}

fn invalid(what: String) -> AimError {
    AimError::new(ErrorCode::DecoderInputInvalid, format!("next-steps.yaml is not valid: {what}"))
}

/// `"11-1F"` or `"78"`, as an inclusive range of bytes.
fn range(text: &str) -> AimResult<(u8, u8)> {
    let byte = |h: &str| {
        u8::from_str_radix(h.trim(), 16).map_err(|_| invalid(format!("{h:?} is not a hex byte")))
    };
    let (low, high) = text.split_once('-').unwrap_or((text, text));
    let (low, high) = (byte(low)?, byte(high)?);
    if low > high {
        return Err(invalid(format!("{text:?} runs backwards")));
    }
    Ok((low, high))
}

impl NextSteps {
    /// The advice embedded in the binary.
    pub fn standard() -> AimResult<NextSteps> {
        let file: NextStepsFile = serde_yaml_ng::from_str(include_str!(
            "../../../vehicle-profiles/generic-obd/next-steps.yaml"
        ))
        .map_err(|e| invalid(e.to_string()))?;
        let groups = file
            .groups
            .into_iter()
            .map(|g| {
                let ranges = g.failure_types.iter().map(|t| range(t)).collect::<AimResult<_>>()?;
                Ok((ranges, Advice { means: g.means, steps: g.steps }))
            })
            .collect::<AimResult<_>>()?;
        Ok(NextSteps {
            groups,
            default: file.default,
            not_now: file.not_now,
            warning_light: file.warning_light,
            safety: file.safety,
        })
    }

    /// Say first that this one is about stopping, steering or airbags.
    pub fn put_safety_first(&self, advice: &mut Advice) {
        advice.steps.insert(0, self.safety.clone());
    }

    /// The advice for one fault.
    ///
    /// `failure_type` is the last byte of a three-byte code, when it has one.
    pub fn advice(&self, failure_type: Option<u8>, active: bool, warning_light: bool) -> Advice {
        let mut advice = failure_type
            .and_then(|b| {
                self.groups.iter().find(|(ranges, _)| {
                    ranges.iter().any(|(low, high)| (*low..=*high).contains(&b))
                })
            })
            .map_or_else(|| self.default.clone(), |(_, a)| a.clone());
        if !active {
            advice.means = format!("{} {}", self.not_now.means, advice.means);
            advice.steps.push(self.not_now.step.clone());
        }
        if warning_light {
            advice.steps.insert(0, self.warning_light.clone());
        }
        advice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advice(byte: u8) -> Advice {
        NextSteps::standard().unwrap().advice(Some(byte), true, false)
    }

    #[test]
    fn a_failure_type_gets_the_advice_for_its_kind() {
        assert!(advice(0x13).means.contains("plug or a wire"));
        assert!(advice(0x78).steps.iter().any(|s| s.contains("calibration")));
        assert!(advice(0x87).means.contains("stopped hearing"));
        let steps = NextSteps::standard().unwrap();
        assert_eq!(steps.advice(None, true, false), steps.advice(Some(0xF3), true, false));
    }

    #[test]
    fn an_old_fault_says_so_and_a_warning_light_comes_first() {
        let steps = NextSteps::standard().unwrap();
        let old = steps.advice(Some(0x87), false, false);
        assert!(old.means.starts_with("It is not happening right now."));
        assert!(old.steps.last().unwrap().contains("in a week or two"));
        assert!(steps.advice(Some(0x13), true, true).steps[0].contains("warning light"));
    }

    /// The rules at the top of the file, as far as a test can hold them.
    #[test]
    fn no_advice_clears_a_code_or_calls_a_car_safe() {
        let steps = NextSteps::standard().unwrap();
        for byte in 0..=u8::MAX {
            for active in [true, false] {
                let a = steps.advice(Some(byte), active, true);
                assert!(!a.steps.is_empty());
                let text = format!("{} {}", a.means, a.steps.join(" ")).to_lowercase();
                for banned in ["clear the code", "erase", "safe to drive", "replace the "] {
                    assert!(!text.contains(banned), "{byte:02X}: {banned:?}");
                }
            }
        }
    }

    /// Every meaning the failure type table gives has advice written for it.
    #[test]
    fn every_named_failure_type_has_its_own_advice() {
        let steps = NextSteps::standard().unwrap();
        let types = crate::failure_types::FailureTypes::standard().unwrap();
        for byte in 1..=u8::MAX {
            if types.meaning(byte).is_some() {
                assert_ne!(steps.advice(Some(byte), true, false), steps.default, "{byte:02X}");
            }
        }
    }
}
