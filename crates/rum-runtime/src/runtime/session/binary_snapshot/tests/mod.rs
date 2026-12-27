use super::*;
use crate::runtime::GLOBAL_CONTEXT;

type Deadline = super::Deadline<1>;

fn encode(session: &Session) -> Result<Vec<u8>> {
    session.encode_binary_snapshot()
}

fn import(bytes: &[u8], stage: Session) -> Result<Session> {
    stage.import_binary_snapshot(bytes)
}

mod attached;
mod canonical;
mod definitions;
mod generations;
mod isolation;
mod malformed;
mod reconstruction;
mod sealed;
mod state;

fn named(name: &str) -> Symbol {
    Symbol::new(GLOBAL_CONTEXT, name)
}

fn eval(session: &mut Session, source: &str) -> Expr {
    let outcome = session.eval_text(source).unwrap();
    assert_eq!(outcome.termination, None, "{source}");
    assert!(
        outcome.messages.is_empty(),
        "{source} -> {:?}",
        outcome.messages
    );
    outcome.value
}

fn own(session: &Session, name: &str) -> Expr {
    session.definition_own_value(&named(name)).unwrap()
}

fn as_symbol(expr: &Expr) -> Symbol {
    let Expr::Atom(Atom::Symbol(symbol)) = expr else {
        panic!("expected symbol: {expr}")
    };
    *symbol
}

fn image(source: &str) -> Vec<u8> {
    let mut s = Session::new();
    s.eval_text(source).unwrap();
    encode(&s).unwrap()
}

// Process counters and interned pairs are permanent. Keep tests that need
// exact deltas or an exhausted allocator separate from every other test.
fn isolated(test: &str, flag: &str, value: &str) -> String {
    let module = module_path!().strip_prefix("rum_runtime::").unwrap();
    let name = format!("{module}::{test}");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--test-threads=1", "--nocapture"])
        .env(flag, value)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

#[test]
fn unknown_flags_are_rejected() {
    let mut bytes = image("x=1");
    bytes[10] = 1;
    assert!(
        import(&bytes, Session::new()).is_err(),
        "accepted flag bit zero"
    );
}

#[test]
fn non_boolean_delay_is_rejected() {
    let mut bytes = image("x=1");
    // One definition, one byte of magnitude, zero guards and empty metadata.
    let delay = bytes.len() - (1 + 7 + 4 + 8);
    assert_eq!(bytes[delay], 0);
    bytes[delay] = 2;
    assert!(import(&bytes, Session::new()).is_err(), "accepted delay=2");
}
