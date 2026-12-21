//! The comparator of ThunderAPI: two responses side by side, with what changed in the status,
//! the headers and the body, after rules that leave out what always changes.
//!
//! The sides may be the same request in two environments, two requests, a request and a
//! capture, or two runs of a request some time apart: the interface runs them with the engine and
//! this crate compares what came back.

pub mod capture;
pub mod diff;
pub mod path;

use serde::{Deserialize, Serialize};

pub use capture::{Capture, Side, Store};
pub use diff::{Change, HeaderChange, Kind, Line, LineTag, Rules};

/// How the bodies were compared.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum BodyDiff {
    Json { changes: Vec<Change> },
    Text { lines: Vec<Line> },
}

impl BodyDiff {
    pub fn count(&self) -> usize {
        match self {
            BodyDiff::Json { changes } => changes.len(),
            BodyDiff::Text { lines } => lines.iter().filter(|l| l.tag != LineTag::Same).count(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub left: Side,
    pub right: Side,
    pub rules: Rules,
    pub status_changed: bool,
    /// The difference in time is above the rule's threshold.
    pub time_changed: bool,
    pub headers: Vec<HeaderChange>,
    pub body: BodyDiff,
    /// Rules that couldn't be read.
    pub rule_errors: Vec<String>,
    pub created: String,
}

impl Comparison {
    /// The two sides have the same status, headers and body (after the rules).
    pub fn same(&self) -> bool {
        !self.status_changed
            && !self.time_changed
            && self.headers.is_empty()
            && self.body.count() == 0
            && self.left.error == self.right.error
    }

    pub fn differences(&self) -> usize {
        usize::from(self.status_changed)
            + usize::from(self.time_changed)
            + self.headers.len()
            + self.body.count()
            + usize::from(self.left.error != self.right.error)
    }

    /// The comparison as JSON, to save or share.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

fn parse_json(side: &Side) -> Option<serde_json::Value> {
    if side.body.trim().is_empty() {
        return None;
    }
    serde_json::from_str(&side.body).ok()
}

pub fn compare(left: &Side, right: &Side, rules: &Rules) -> Comparison {
    let compiled = diff::Compiled::new(rules);
    let body = match (parse_json(left), parse_json(right)) {
        (Some(a), Some(b)) => BodyDiff::Json {
            changes: diff::json(&a, &b, &compiled),
        },
        _ => BodyDiff::Text {
            lines: diff::text(&left.body, &right.body, rules),
        },
    };
    let time_changed = rules.time_threshold_ms > 0
        && left.time_ms.abs_diff(right.time_ms) > rules.time_threshold_ms;
    Comparison {
        left: left.clone(),
        right: right.clone(),
        rules: rules.clone(),
        status_changed: left.status != right.status,
        time_changed,
        headers: diff::headers(&left.headers, &right.headers, rules),
        body,
        rule_errors: compiled.errors.clone(),
        created: jiff::Timestamp::now().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(status: u16, body: &str) -> Side {
        Side {
            status,
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("Date".into(), format!("{status}")),
            ],
            body: body.into(),
            time_ms: 100,
            ..Side::default()
        }
    }

    #[test]
    fn environments_side_by_side() {
        let a = side(200, r#"{"id":1,"requestId":"x1","items":[1,2]}"#);
        let b = side(200, r#"{"id":1,"requestId":"y2","items":[1,2]}"#);
        let rules = Rules {
            ignore_paths: vec!["$.requestId".into()],
            ..Rules::default()
        };
        let c = compare(&a, &b, &rules);
        assert!(c.same(), "{c:?}");
        let c = compare(&a, &side(500, "oops"), &Rules::default());
        assert!(c.status_changed);
        assert!(matches!(c.body, BodyDiff::Text { .. }));
        assert!(c.differences() >= 2);
        let back: Comparison = serde_json::from_str(&c.to_json()).unwrap();
        assert_eq!(back.differences(), c.differences());
    }
}
