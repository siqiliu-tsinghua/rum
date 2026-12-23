//! Count real selector dispatches in the installed VM. Run each control
//! both without instrumentation and with the existing logical profiler.
use rum_runtime::{LogicalProfileTestLease, Session};

mod children;
mod dispatch;
mod forwarding;
mod guards;
mod lifecycle;
mod matching;
mod preparation;
mod traversal;
mod witnesses;

struct Run<'a> {
    lease: &'a LogicalProfileTestLease,
    mode: &'a str,
    trace: bool,
}

fn exercise(test: &str, cases: impl Fn(&Run<'_>)) {
    if let Ok(mode) = std::env::var(super::CHILD_MODE) {
        let lease = Session::logical_profile_test_acquire();
        for trace in [false, true] {
            cases(&Run {
                lease: &lease,
                mode: &mode,
                trace,
            });
        }
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let path = format!("oracle::fixtures::logical_profile::settled::{test}");
    for mode in super::MODES {
        let child = super::command(&exe, mode, &path).output().unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && stdout.contains("test result: ok. 1 passed"),
            "{mode} {stdout} {}",
            String::from_utf8_lossy(&child.stderr)
        );
        println!("{test} {mode} ordinary and traced passed");
    }
}

impl Run<'_> {
    fn session(&self) -> Session {
        let mut s = Session::new_suspension_vm();
        rum_stdlib::install_core(&mut s);
        s.enable_tracing(self.trace);
        rum_runtime::test_logical_profile_reset(self.lease);
        s
    }

    fn counts(&self, source: &str, part: u64, first: u64, pending_first: u64) {
        let rows = Session::logical_profile_test_rows();
        if self.mode == "disabled" {
            assert!(rows.is_empty(), "{source} {rows:?}");
            return;
        }
        if !matches!(self.mode, "timing" | "all") {
            assert!(
                rows.iter().all(|(key, _)| !key.starts_with("Builtin {")),
                "{source} {rows:?}"
            );
            return;
        }
        for (name, expected, open) in [("Part", part, 0), ("First", first, pending_first)] {
            let prefix = format!("Builtin {{ symbol: {:?},", rum_core::Symbol::system(name));
            let mut total = [0; 10];
            for (_, row) in rows.iter().filter(|(key, _)| key.starts_with(&prefix)) {
                for (n, x) in total.iter_mut().zip(row) {
                    *n += x;
                }
            }
            assert_eq!(
                total,
                [expected, expected, 0, 0, 0, 0, 0, 0, 0, open],
                "{name} dispatch, trace={} {source}",
                self.trace
            );
        }
    }

    fn finished(&self, source: &str, part: u64, first: u64) {
        self.counts(source, part, first, 0);
        for (key, row) in Session::logical_profile_test_rows() {
            assert_eq!(row[0], row[1] + row[2] + row[8], "{source} {key} {row:?}");
            assert_eq!(row[9], 0, "open record {source} {key}");
        }
        Session::logical_profile_test_assert_quiescent();
    }
}
