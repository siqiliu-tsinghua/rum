use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;
use rum_core::SharedExpr;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Owners {
    bytes: Vec<(&'static str, usize)>,
    calls: Vec<String>,
    symbols: Vec<(Symbol, u64, bool)>,
    capacities: (usize, usize),
    stride: usize,
}

pub(super) fn owners(s: &Session) -> Owners {
    // Compare the contents (including duplicates) of address-keyed entries,
    // not pointers between sessions. Pointer independence is checked below.
    let mut calls: Vec<_> = s
        .call_stability_cache
        .values()
        .map(|e| {
            format!(
                "{:?} {:?} {} {} {:?} {:?}",
                e.head, e.args, e.generation, e.stable, e.bloom, e.dirty_snapshot
            )
        })
        .collect();
    calls.sort();
    let mut symbols: Vec<_> = s
        .stable_symbol_cache
        .iter()
        .map(|(&k, e)| (k, e.generation, e.stable))
        .collect();
    symbols.sort();
    Owners {
        calls,
        symbols,
        capacities: (
            s.call_stability_cache.capacity(),
            s.stable_symbol_cache.capacity(),
        ),
        stride: s.stability_native_stack_poll_counter as usize,
        bytes: MemoryOwner::ALL
            .iter()
            .map(|&o| (o.name(), s.walked_memory_owner_bytes(o)))
            .collect(),
    }
}

fn independent(a: &Expr, b: &Expr) {
    assert_eq!(a, b);
    if let (Expr::Call { head: h, args: x }, Expr::Call { head: j, args: y }) = (a, b) {
        assert!(
            !SharedExpr::ptr_eq(h, j) && !SharedArgs::ptr_eq(x, y),
            "stored compound identity escaped"
        );
        for (i, (a, b)) in x.iter().zip(y.iter()).enumerate() {
            independent(a, b);
            if let Expr::Call { head, args } = b {
                for sibling in &y[..i] {
                    if let Expr::Call { head: h, args: xs } = sibling {
                        assert!(
                            !SharedExpr::ptr_eq(head, h) && !SharedArgs::ptr_eq(args, xs),
                            "sibling rules share storage"
                        );
                    }
                }
            }
        }
    }
}

const RULES15_ACCOUNTING_CHILD_ENV: &str = "RUM_RULES15_ACCOUNTING_CHILD";

#[test]
fn stored_and_discarded_reads_have_fresh_rule_and_list_owners() {
    // The pinned stability-cache entries depend on the bloom bits of freshly
    // interned symbols; sibling tests interning symbols concurrently shift
    // those ids. Run the exact test alone in a child process so its interned
    // order is fixed.
    if std::env::var_os(RULES15_ACCOUNTING_CHILD_ENV).is_none() {
        let current_exe = std::env::current_exe().unwrap();
        let test_name = format!(
            "{}::stored_and_discarded_reads_have_fresh_rule_and_list_owners",
            module_path!()
                .strip_prefix("rum_runtime::")
                .unwrap_or(module_path!())
        );
        let output = std::process::Command::new(current_exe)
            .arg("--exact")
            .arg(test_name)
            .arg("--nocapture")
            .arg("--test-threads=1")
            .env(RULES15_ACCOUNTING_CHILD_ENV, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "accounting child failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    for width in [3, 16] {
        for park in [false, true] {
            let mut reference = None;
            for ordinary in [true, false] {
                let (mut s, stored) = fixture(width);
                let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
                let expr = if width == 3 {
                    let Expr::Call { args, .. } = s.eval_request("{g,g}").unwrap().value else {
                        panic!()
                    };
                    independent(&stored, &args[0]);
                    independent(&stored, &args[1]);
                    independent(&args[0], &args[1]);
                    "Do[x=g,{4}]"
                } else {
                    "g"
                };
                if park {
                    assert!(
                        matches!(s.eval_request(&format!(r#"{expr};InputString["after"];123"#)).unwrap_err().error,SessionRequestError::InputRequired{request} if request.prompt=="after")
                    );
                } else {
                    let result = s.eval_request(expr).unwrap();
                    if width == 16 {
                        independent(&stored, &result.value);
                    }
                }
                let snapshot = owners(&s);
                let entries = (
                    snapshot.calls.len(),
                    snapshot.capacities.0,
                    s.walked_memory_owner_bytes(MemoryOwner::CallStabilityCache),
                );
                println!(
                    "width={width} parked={park} ordinary={ordinary} calls/capacity/charge={entries:?} stride={}",
                    snapshot.stride
                );
                if cfg!(target_pointer_width = "64") && width == 3 {
                    assert_eq!(entries, (21, 28, 7514));
                }
                if ordinary {
                    reference = Some(snapshot);
                } else {
                    assert_eq!(Some(snapshot), reference);
                }
                s.current_memory_limit = Some(usize::MAX);
                s.note_accounting_arm();
                s.assert_maintained_memory_accounting();
                if park {
                    assert_eq!(
                        s.resume_eval_request_with_input("x").unwrap().value,
                        Expr::small_integer(123)
                    );
                }
            }
        }
    }
}

#[test]
fn a_cold_selected_read_pays_for_each_stable_symbol_entry() {
    let _entry = NativeStackEntry::enter();
    let mut reference = None;
    for ordinary in [true, false] {
        let (mut s, _) = fixture(3);
        let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
        s.clear_evaluation_caches();
        assert!(s.stable_symbol_cache.is_empty());
        s.eval_request("g").unwrap();
        let keys = (1..=3)
            .filter(|i| {
                s.stable_symbol_cache
                    .contains_key(&Symbol::new("Global`", format!("k{i}")))
            })
            .collect::<Vec<_>>();
        let charge = s.walked_memory_owner_bytes(MemoryOwner::StableSymbolCache);
        println!("cold symbols ordinary={ordinary} keys={keys:?} charge={charge}");
        assert_eq!(keys, [1, 2, 3], "key warming omitted, charge={charge}");
        if ordinary {
            reference = Some(charge);
        } else {
            assert_eq!(Some(charge), reference);
        }
    }
}
