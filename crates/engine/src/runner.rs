//! The collection runner: a folder or the whole collection, in order, as many times as asked,
//! with a row of a data file (CSV or JSON) per iteration. Scripts may jump
//! (`bru.runner.setNextRequest`), skip (`skipRequest`) or stop (`stopExecution`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value as Json;
use thunderapi_collection::{Collection, RequestKind};

use crate::exec::{self, Context, Outcome, RunRequest};
use crate::prepare;
use crate::script::ScriptResponse;
use crate::vars::Vars;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// At least 1.
    pub iterations: u32,
    /// Between requests.
    pub delay: Duration,
    /// One row per iteration (the last one repeats if there are more iterations than rows).
    pub data: Vec<BTreeMap<String, String>>,
    /// Only requests with any of these tags (empty, all).
    pub tags_include: Vec<String>,
    pub tags_exclude: Vec<String>,
    /// Stop at the first request that fails.
    pub bail: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Iteration {
        number: u32,
        of: u32,
    },
    Started {
        index: usize,
        id: String,
        name: String,
    },
    Finished {
        index: usize,
        id: String,
        name: String,
        iteration: u32,
        outcome: Box<Outcome>,
    },
    Done(Summary),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub requests: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub tests_passed: usize,
    pub tests_failed: usize,
    pub assertions_passed: usize,
    pub assertions_failed: usize,
    pub duration: Duration,
    /// It ended before its time: cancelled, `stopExecution` or `bail`.
    pub stopped: bool,
}

/// The requests a run goes through: those under `folder` (`""`, all) that pass the tags.
pub fn selection(collection: &Collection, folder: &str, options: &Options) -> Vec<String> {
    collection
        .requests_under(folder)
        .into_iter()
        .filter(|n| {
            let tags = n.request().map(|r| r.tags.as_slice()).unwrap_or_default();
            // A connection has no end: it isn't part of a run.
            if n.request()
                .is_some_and(|r| r.kind == RequestKind::Websocket)
            {
                return false;
            }
            (options.tags_include.is_empty()
                || tags.iter().any(|t| options.tags_include.contains(t)))
                && !tags.iter().any(|t| options.tags_exclude.contains(t))
        })
        .map(|n| n.id.clone())
        .collect()
}

/// Runs `ids` of `collection`. `vars` comes with the environment, collection and global layers
/// and leaves with what the scripts changed.
pub async fn run(
    collection: Arc<Collection>,
    ids: Vec<String>,
    vars: &mut Vars,
    ctx: &Context,
    options: &Options,
    on_event: &mut (dyn FnMut(Event) + Send),
) -> Summary {
    let started = Instant::now();
    let mut summary = Summary::default();
    let mut ctx = ctx.clone();
    ctx.mode = "runner".into();
    // Every row of the data is used, also when only one iteration is asked for.
    let iterations = options.iterations.max(options.data.len() as u32).max(1);
    // The columns of the data are of this run: what they hid comes back when it ends.
    let columns: BTreeSet<&String> = options.data.iter().flat_map(BTreeMap::keys).collect();
    let hidden: Vec<(String, Json)> = vars
        .runtime
        .iter()
        .filter(|(k, _)| columns.contains(k))
        .cloned()
        .collect();
    'outer: for iteration in 0..iterations {
        on_event(Event::Iteration {
            number: iteration + 1,
            of: iterations,
        });
        if let Some(row) = options
            .data
            .get(iteration as usize)
            .or_else(|| options.data.last())
        {
            for (k, v) in row {
                vars.set_runtime(k, Json::String(v.clone()));
            }
        }
        let mut index = 0;
        while index < ids.len() {
            if ctx.cancel.is_cancelled() {
                summary.stopped = true;
                break 'outer;
            }
            let id = &ids[index];
            let Some(node) = collection.find(id) else {
                index += 1;
                continue;
            };
            let Some(request) = node.request() else {
                index += 1;
                continue;
            };
            let name = node.name.clone();
            on_event(Event::Started {
                index,
                id: id.clone(),
                name: name.clone(),
            });
            let plan = prepare::plan(&collection, id, request.clone());
            ctx.run_request = Some(request_runner(
                collection.clone(),
                vars.clone(),
                ctx.clone(),
            ));
            let outcome = exec::execute(&plan, vars, &ctx).await;
            summary.requests += 1;
            if outcome.skipped {
                summary.skipped += 1;
            } else if outcome.passed() {
                summary.passed += 1;
            } else {
                summary.failed += 1;
            }
            summary.tests_passed += outcome.tests.iter().filter(|t| t.passed).count();
            summary.tests_failed += outcome.tests.iter().filter(|t| !t.passed).count();
            summary.assertions_passed += outcome.assertions.iter().filter(|a| a.passed).count();
            summary.assertions_failed += outcome.assertions.iter().filter(|a| !a.passed).count();
            let failed = !outcome.skipped && !outcome.passed();
            let stop = outcome.stop;
            let next = outcome.next_request.clone();
            on_event(Event::Finished {
                index,
                id: id.clone(),
                name,
                iteration: iteration + 1,
                outcome: Box::new(outcome),
            });
            if stop || (failed && options.bail) {
                summary.stopped = true;
                break 'outer;
            }
            index = match next {
                None => index + 1,
                Some(None) => {
                    summary.stopped = true;
                    break 'outer;
                }
                Some(Some(target)) => {
                    let found = ids.iter().position(|i| {
                        collection.find(i).is_some_and(|n| n.name == target) || i == &target
                    });
                    match found {
                        Some(i) => i,
                        None => {
                            log::warn!(
                                "setNextRequest: there is no request \"{target}\" in this run"
                            );
                            summary.stopped = true;
                            break 'outer;
                        }
                    }
                }
            };
            if !options.delay.is_zero() && index < ids.len() {
                tokio::select! {
                    () = tokio::time::sleep(options.delay) => {}
                    () = ctx.cancel.cancelled() => {}
                }
            }
        }
    }
    vars.runtime.retain(|(k, _)| !columns.contains(k));
    vars.runtime.extend(hidden);
    summary.duration = started.elapsed();
    on_event(Event::Done(summary.clone()));
    summary
}

static DEPTH: AtomicUsize = AtomicUsize::new(0);

/// `bru.runRequest(path)`: runs another request with a copy of the variables, at most 5 deep.
pub fn request_runner(collection: Arc<Collection>, vars: Vars, ctx: Context) -> RunRequest {
    Arc::new(move |path: &str| {
        let wanted = path.trim().trim_start_matches('/').replace('\\', "/");
        let node = collection
            .requests()
            .into_iter()
            .find(|n| {
                n.id == wanted
                    || n.id.strip_suffix(".yml") == Some(wanted.as_str())
                    || n.id.strip_suffix(".yaml") == Some(wanted.as_str())
            })
            .ok_or_else(|| format!("there is no request \"{path}\""))?;
        let request = node
            .request()
            .cloned()
            .ok_or_else(|| format!("{path} is not a request"))?;
        if DEPTH.fetch_add(1, Ordering::SeqCst) >= 5 {
            DEPTH.fetch_sub(1, Ordering::SeqCst);
            return Err("bru.runRequest: too many requests inside each other".into());
        }
        let plan = prepare::plan(&collection, &node.id, request);
        let mut vars = vars.clone();
        let mut inner = ctx.clone();
        inner.run_request = Some(request_runner(
            collection.clone(),
            vars.clone(),
            ctx.clone(),
        ));
        let outcome = ctx.handle.block_on(exec::execute(&plan, &mut vars, &inner));
        DEPTH.fetch_sub(1, Ordering::SeqCst);
        match (outcome.response, outcome.error) {
            (Some(r), _) => {
                serde_json::to_value(ScriptResponse::from_response(&r)).map_err(|e| e.to_string())
            }
            (None, Some(e)) => Err(e),
            (None, None) => Err("the request was skipped".into()),
        }
    })
}

/// Rows of a data file: a JSON list of objects, or CSV with a header row.
pub fn parse_data(text: &str) -> Result<Vec<BTreeMap<String, String>>, String> {
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('[') {
        let list: Vec<Json> = serde_json::from_str(trimmed).map_err(|e| e.to_string())?;
        return list
            .into_iter()
            .map(|row| match row {
                Json::Object(map) => Ok(map
                    .into_iter()
                    .map(|(k, v)| {
                        let v = match v {
                            Json::String(s) => s,
                            other => other.to_string(),
                        };
                        (k, v)
                    })
                    .collect()),
                _ => Err("each row of the JSON file must be an object".to_owned()),
            })
            .collect();
    }
    let rows = csv_rows(trimmed);
    let Some((header, rest)) = rows.split_first() else {
        return Ok(Vec::new());
    };
    Ok(rest
        .iter()
        .filter(|r| !(r.len() == 1 && r[0].is_empty()))
        .map(|r| {
            header
                .iter()
                .enumerate()
                .map(|(i, h)| (h.trim().to_owned(), r.get(i).cloned().unwrap_or_default()))
                .collect()
        })
        .collect())
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                other => field.push(other),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            other => field.push(other),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_files() {
        let csv = "user,pass\r\nana,\"a,b\"\nluis,\"say \"\"hi\"\"\"\n";
        let rows = parse_data(csv).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["pass"], "a,b");
        assert_eq!(rows[1]["pass"], "say \"hi\"");
        let json = parse_data("[{\"n\": 1, \"s\": \"x\"}]").unwrap();
        assert_eq!(json[0]["n"], "1");
        assert!(parse_data("[1]").is_err());
    }
}
