//! Private pilot installation: the armed Extract companion on the restricted
//! multiple positive position shape. Production installs no companion; every
//! other shape stays a pending case. No suspension point is invented here.
use super::{
    check::{Gap, coverage},
    record::Recording,
    *,
};
use crate::runtime::{
    BuiltinFn, BuiltinSpec, Capability, CapabilityPolicy, EvalError, MemoryGrowthContract, Session,
    SessionRequestError, system_expr,
};
use rum_core::{Atom, SharedArgs};

const SLOT: usize = size_of::<Expr>();
const HIGH: usize = 8388608;

fn install_accounted_extract(session: &mut Session) {
    let name = Symbol::system("Extract");
    let spec = session
        .builtin_dispatch_spec_for_symbol(&name)
        .expect("catalog Extract is installed");
    session.register_accounting_builtin(
        spec,
        crate::runtime::accounting_mode::eval_accounted_extract,
    );
}

fn accounted() -> Session {
    let mut session = Session::new();
    session.bind_core_vm_builtins(install_accounted_extract);
    session
}

fn independent(expr: &Expr) -> usize {
    match occurrence::expression(expr) {
        Bytes::Exact(bytes) => bytes,
        Bytes::Invalid => panic!("invalid occurrence measurement"),
    }
}

fn admitted(log: &Recording) -> Vec<(usize, usize, usize)> {
    log.events
        .iter()
        .filter_map(|event| match event.action {
            Action::Admit {
                session,
                retained,
                bytes,
                ..
            } => Some((session, retained, bytes)),
            _ => None,
        })
        .collect()
}

fn states(log: &Recording) -> Vec<State> {
    log.events
        .iter()
        .filter_map(|event| match event.action {
            Action::Changed(state) | Action::Transfer(state) => Some(state),
            _ => None,
        })
        .collect()
}

fn abandons(log: &Recording) -> Vec<State> {
    log.events
        .iter()
        .filter_map(|event| match event.action {
            Action::Abandon(state) => Some(state),
            _ => None,
        })
        .collect()
}

fn positions(count: usize) -> String {
    vec!["{1}"; count].join(",")
}

/// The borrowed child's occurrence weight and the materialized clone's
/// weight. A String clone allocates exactly its payload length, never the
/// source literal's spare capacity; the assertions below falsify that
/// model against the observer's real collection reads.
fn source_weights(session: &Session, body: &str) -> (usize, usize) {
    let lowered = session.lower_text(body).unwrap();
    let Expr::Call { args, .. } = &lowered else {
        panic!("lowered extract call")
    };
    let Expr::Call {
        args: source_args, ..
    } = &args[0]
    else {
        panic!("list source")
    };
    let child = independent(&source_args[0]);
    let Expr::Atom(Atom::String(text)) = &source_args[0] else {
        panic!("expected string child")
    };
    (child, SLOT + text.len())
}

mod boundaries;
mod lifecycle;
mod routing;
