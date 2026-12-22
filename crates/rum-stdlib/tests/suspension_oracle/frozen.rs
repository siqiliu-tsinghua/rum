//! Frozen D1 semantic observations independent of live queued/paused agreement.
use super::support::observe::{Observation, Rejection};
use crate::oracle::descriptors::{Checks, Fixture, ResultView};
use rum_core::{Atom, Expr};
use rum_runtime::TraceEvent;
use sha2::{Digest, Sha256};
use std::fmt::Write;

#[derive(Default)]
struct Transcript(String);

impl Transcript {
    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Atom(Atom::Symbol(symbol)) => {
                write!(
                    self.0,
                    "S{:?}",
                    (symbol.context(), symbol.name(), symbol.identity())
                )
                .unwrap();
            }
            Expr::Atom(value) => write!(self.0, "A{value:?}").unwrap(),
            Expr::Call { head, args } => {
                self.0.push('(');
                self.expr(head);
                self.list(args);
                self.0.push(')');
            }
        }
    }
    fn list(&mut self, exprs: &[Expr]) {
        self.0.push('[');
        for e in exprs {
            self.expr(e);
            self.0.push(',');
        }
        self.0.push(']');
    }
    fn observation(&mut self, view: &Observation) {
        write!(
            self.0,
            "O{:?}",
            (&view.error, view.termination, &view.messages, &view.prints)
        )
        .unwrap();
        if let Some(v) = &view.value {
            self.expr(v);
        }
        for event in &view.trace {
            match event {
                TraceEvent::DefinitionStored {
                    symbol,
                    kind,
                    value,
                } => {
                    write!(self.0, "D{symbol:?}{kind:?}").unwrap();
                    self.expr(value);
                }
                TraceEvent::RuleApplied {
                    source,
                    input,
                    rule,
                    result,
                } => {
                    write!(self.0, "R{source:?}").unwrap();
                    self.expr(input);
                    self.expr(rule);
                    self.expr(result);
                }
                TraceEvent::EvaluationPass { before, after } => {
                    self.0.push('P');
                    self.expr(before);
                    self.expr(after);
                }
            }
        }
        self.0.push(';');
    }
    fn record(&mut self, pauses: &[Observation], final_view: &Observation, state: &[Expr]) {
        for p in pauses {
            self.observation(p);
        }
        self.0.push('|');
        self.observation(final_view);
        self.list(state);
    }
}

fn fingerprint(parts: &[&str]) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for bytes in parts.iter().map(|p| p.as_bytes()) {
        for byte in (bytes.len() as u64).to_le_bytes().iter().chain(bytes) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    format!("fnv1a64:{hash:016x}")
}

pub(super) fn key(f: &Fixture) -> String {
    let setup = format!(
        "{:?}",
        (
            &f.source,
            &f.setup,
            &f.pauses,
            &f.projections,
            &f.duration_paths,
            &f.files,
            f.profile_trace,
            f.logical_profile
        )
    );
    format!(
        "{}\t{}\t{}",
        f.id,
        fingerprint(&[&setup]),
        if f.trace_replay { "T" } else { "" }
    )
}

// The pool and its keys were emitted by running the green D1 oracle with
// both hash configurations. Symbols are compared by context, name and
// identity. Keep normalization in the fixture (declared duration paths only).
// Never select an expectation from the observed result.
fn expected(key: &str) -> &'static str {
    use std::collections::BTreeMap;
    static PINS: std::sync::OnceLock<BTreeMap<String, &'static str>> = std::sync::OnceLock::new();
    let pins = PINS.get_or_init(|| {
        let mut pool = Vec::new();
        let mut pins = BTreeMap::new();
        for line in include_str!("inventory/d1-observations.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
        {
            let mut parts = line.split('\t');
            let id = parts.next().unwrap();
            let Some(setup) = parts.next() else {
                assert_eq!(id.len(), 64);
                pool.push(id);
                continue;
            };
            for part in parts {
                let (delivery, index) = part.split_once('=').unwrap();
                let pin = pool[index.parse::<usize>().unwrap()];
                assert!(
                    pins.insert(format!("{id}\t{setup}\t{delivery}"), pin)
                        .is_none()
                );
            }
        }
        assert_eq!((pool.len(), pins.len()), (6306, 12945));
        pins
    });
    pins.get(key)
        .copied()
        .unwrap_or_else(|| panic!("missing D1 observation {key}"))
}

pub(super) fn digest(data: &str) -> String {
    format!("{:x}", Sha256::digest(data.as_bytes()))
}

fn pin(key: &str, data: &str) {
    assert_eq!(
        digest(data),
        expected(key),
        "D1 transcript mismatch {key}: {data}"
    );
}

fn encode(v: &ResultView) -> Transcript {
    let mut t = Transcript::default();
    t.record(&v.pauses, &v.observation, &v.projections);
    t.expr(&v.log);
    t
}

// The comparator must detect an identical defect in both live deliveries.
// Run these probes on a traced, two-pause, effectful SortBy program.
pub(super) fn negative_controls(f: &Fixture, v: &ResultView) {
    let k = format!("{}Pf", key(f));
    let reference = expected(&k);
    assert_eq!(digest(&encode(v).0), reference);
    for field in [
        "answer",
        "prompt",
        "trace",
        "print",
        "diagnostic",
        "state",
        "log",
    ] {
        let mut changed = ResultView {
            pauses: v.pauses.clone(),
            observation: v.observation.clone(),
            projections: v.projections.clone(),
            log: v.log.clone(),
        };
        match field {
            "answer" => changed.observation.value = None,
            "prompt" => changed.pauses[0].error = None,
            "trace" => {
                changed.observation.trace.pop().unwrap();
            }
            "print" => {
                changed.observation.prints.pop().unwrap();
            }
            "diagnostic" => changed
                .observation
                .messages
                .push(rum_runtime::RuntimeMessage {
                    symbol: "SortBy".into(),
                    tag: "unexpected".into(),
                    text: "unexpected".into(),
                }),
            "state" => {
                changed.projections.pop().unwrap();
            }
            "log" => changed.log = Expr::system_symbol("Null"),
            _ => panic!("unrecognized control {field}"),
        }
        assert_ne!(digest(&encode(&changed).0), reference, "undetected {field}");
        println!("D2 FROZEN CONTROL {field} RED");
    }
}

pub fn complete(f: &Fixture, queued: bool, checks: Checks, view: &Result<ResultView, Rejection>) {
    let mut t = Transcript::default();
    match view {
        Ok(v) => t = encode(v),
        Err(e) => write!(t.0, "X{e:?}").unwrap(),
    }
    let flags = (checks.transcript as u8) * 8
        + (checks.equality as u8) * 4
        + (checks.expectations as u8) * 2
        + checks.queue as u8;
    pin(
        &format!("{}{}{flags:x}", key(f), if queued { "Q" } else { "P" }),
        &t.0,
    );
}

pub fn cancel(
    f: &Fixture,
    index: usize,
    pauses: &[Observation],
    done: &Observation,
    state: &[Expr],
) {
    let mut t = Transcript::default();
    t.record(pauses, done, state);
    pin(&format!("{}C{index}", key(f)), &t.0);
}
pub fn installed(
    source: &str,
    cancel: Option<usize>,
    done: &rum_runtime::SessionEvalResponse,
    waits: &[rum_runtime::SessionRequestFailure],
    value: &Expr,
) {
    let mut t = Transcript::default();
    let waits = waits
        .iter()
        .map(|w| Observation::from_output(&Err(w.clone())))
        .collect::<Vec<_>>();
    t.record(
        &waits,
        &Observation::from_output(&Ok(done.clone())),
        std::slice::from_ref(value),
    );
    pin(
        &format!(
            "installed\t{}\t{:?}-{}",
            fingerprint(&[source]),
            cancel,
            waits.len()
        ),
        &t.0,
    );
}
