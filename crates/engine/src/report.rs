//! The results of a run as a file: JSON to read with other programs, JUnit for continuous
//! integration. Only names, results and times: neither headers nor bodies, and URLs without
//! their query, so a report can be shared.

use serde_json::json;

use crate::exec::Outcome;
use crate::runner::Summary;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    Junit,
}

/// One request of a run.
pub struct Entry<'a> {
    pub iteration: u32,
    pub id: &'a str,
    pub name: &'a str,
    pub outcome: &'a Outcome,
}

pub fn write(format: Format, title: &str, entries: &[Entry<'_>], summary: &Summary) -> String {
    match format {
        Format::Json => to_json(title, entries, summary),
        Format::Junit => to_junit(title, entries, summary),
    }
}

fn plain_url(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or_default()
}

fn millis(o: &Outcome) -> u128 {
    o.response.as_ref().map_or(0, |r| r.time.as_millis())
}

/// The checks of a request: name and, if it failed, why.
fn checks(o: &Outcome) -> Vec<(String, Option<String>)> {
    let failed = |passed: bool, error: &Option<String>| {
        (!passed).then(|| error.clone().unwrap_or_else(|| "failed".into()))
    };
    let mut out: Vec<(String, Option<String>)> = o
        .assertions
        .iter()
        .map(|a| {
            let name = format!("{} {} {}", a.expression, a.operator, a.value);
            (name.trim_end().to_owned(), failed(a.passed, &a.error))
        })
        .collect();
    out.extend(
        o.tests
            .iter()
            .map(|t| (t.name.clone(), failed(t.passed, &t.error))),
    );
    out.extend(
        o.script_errors
            .iter()
            .map(|e| (format!("script: {}", e.label), Some(e.error.clone()))),
    );
    out
}

fn to_json(title: &str, entries: &[Entry<'_>], s: &Summary) -> String {
    let results: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| {
            json!({
                "iteration": e.iteration,
                "path": e.id,
                "name": e.name,
                "method": e.outcome.sent.as_ref().map(|x| x.method.as_str()),
                "url": e.outcome.sent.as_ref().map(|x| plain_url(&x.url)),
                "status": e.outcome.response.as_ref().map(|r| r.status),
                "durationMs": millis(e.outcome) as u64,
                "skipped": e.outcome.skipped,
                "passed": !e.outcome.skipped && e.outcome.passed(),
                "error": e.outcome.error,
                "checks": checks(e.outcome).into_iter().map(|(name, error)| json!({
                    "name": name,
                    "passed": error.is_none(),
                    "error": error,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let report = json!({
        "name": title,
        "summary": {
            "requests": s.requests,
            "passed": s.passed,
            "failed": s.failed,
            "skipped": s.skipped,
            "stopped": s.stopped,
            "durationMs": s.duration.as_millis() as u64,
        },
        "results": results,
    });
    serde_json::to_string_pretty(&report).unwrap_or_default()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            // Not allowed in XML 1.0.
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn to_junit(title: &str, entries: &[Entry<'_>], s: &Summary) -> String {
    let mut suites = String::new();
    let (mut tests, mut failures) = (0, 0);
    for e in entries {
        let seconds = millis(e.outcome) as f64 / 1000.0;
        let mut name = e.name.to_owned();
        if entries.iter().any(|x| x.iteration > 1) {
            name.push_str(&format!(" #{}", e.iteration));
        }
        let class = escape(&name);
        // The request itself is a case, so one without checks counts too.
        let mut cases = vec![("request".to_owned(), e.outcome.error.clone())];
        cases.extend(checks(e.outcome));
        let failed = cases.iter().filter(|(_, error)| error.is_some()).count();
        tests += cases.len();
        failures += failed;
        let skipped = usize::from(e.outcome.skipped);
        suites.push_str(&format!(
            "  <testsuite name=\"{class}\" tests=\"{}\" failures=\"{failed}\" skipped=\"{skipped}\" time=\"{seconds:.3}\">\n",
            cases.len()
        ));
        for (i, (case, error)) in cases.iter().enumerate() {
            let time = if i == 0 { seconds } else { 0.0 };
            suites.push_str(&format!(
                "    <testcase classname=\"{class}\" name=\"{}\" time=\"{time:.3}\"",
                escape(case)
            ));
            match error {
                Some(error) => suites.push_str(&format!(
                    ">\n      <failure message=\"{}\"/>\n    </testcase>\n",
                    escape(error)
                )),
                None if e.outcome.skipped => {
                    suites.push_str(">\n      <skipped/>\n    </testcase>\n");
                }
                None => suites.push_str("/>\n"),
            }
        }
        suites.push_str("  </testsuite>\n");
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"{}\" tests=\"{tests}\" failures=\"{failures}\" time=\"{:.3}\">\n{suites}</testsuites>\n",
        escape(title),
        s.duration.as_secs_f64()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Outgoing;
    use crate::script::TestResult;

    #[test]
    fn reports_say_what_failed_and_hide_the_query() {
        let outcome = Outcome {
            sent: Some(Outgoing {
                method: "GET".into(),
                url: "https://a.test/x?token=s3cret".into(),
                headers: vec![("Authorization".into(), "s3cret".into())],
                ..Outgoing::default()
            }),
            tests: vec![TestResult {
                name: "a < b".into(),
                passed: false,
                error: Some("expected \"1\"".into()),
            }],
            ..Outcome::default()
        };
        let entries = [Entry {
            iteration: 1,
            id: "x.yml",
            name: "X & Y",
            outcome: &outcome,
        }];
        let junit = write(Format::Junit, "Api", &entries, &Summary::default());
        assert!(junit.contains("tests=\"2\" failures=\"1\""), "{junit}");
        assert!(junit.contains("name=\"a &lt; b\""));
        assert!(junit.contains("message=\"expected &quot;1&quot;\""));
        let json = write(Format::Json, "Api", &entries, &Summary::default());
        assert!(json.contains("\"url\": \"https://a.test/x\""));
        assert!(!json.contains("s3cret") && !junit.contains("s3cret"));
    }
}
