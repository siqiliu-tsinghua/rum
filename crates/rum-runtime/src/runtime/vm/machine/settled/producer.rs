//! A callback can only attest its own final residual. No expression,
//! message or reference into the operand stack crosses the callback ABI.
use super::Session;
use rum_core::Expr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::runtime::vm) enum Selection {
    Ordinary,
    Failed,
    Default,
    Reply,
    Saved,
    TestReply,
    TestSaved,
}

struct Invocation<'a> {
    session: &'a mut Session,
    outer: Option<Selection>,
}

impl Drop for Invocation<'_> {
    fn drop(&mut self) {
        self.session.engine.debug.selection = self.outer;
    }
}

impl Session {
    pub(in crate::runtime::vm) fn selection_result<T>(
        &mut self,
        issue: impl FnOnce(&mut Session) -> T,
    ) -> (T, Selection) {
        let outer = self.engine.debug.selection.replace(Selection::Ordinary);
        let slot = Invocation {
            session: self,
            outer,
        };
        let result = issue(slot.session);
        (
            result,
            slot.session
                .engine
                .debug
                .selection
                .unwrap_or(Selection::Ordinary),
        )
    }

    /// Return the canonical, failed selection from the current VM callback.
    /// Without a receiving invocation this has ordinary expression semantics.
    #[doc(hidden)]
    pub fn failed_selection(&mut self, value: Expr) -> Expr {
        if let Some(slot) = &mut self.engine.debug.selection {
            *slot = Selection::Failed;
        }
        value
    }

    /// First exhausted a lazy stream and selected the original held default.
    #[doc(hidden)]
    pub fn first_default_selected(&mut self) {
        if let Some(slot) = &mut self.engine.debug.selection {
            *slot = Selection::Default;
        }
    }

    /// Identify a yielded or forwarded candidate in a First pull. A filter
    /// keeps a copy while its predicate is evaluated. No guest value or
    /// position is retained by the session.
    #[doc(hidden)]
    pub fn first_item_selected(&mut self, saved: bool, retain: bool) {
        if let Some(slot) = &mut self.engine.debug.selection {
            *slot = match (saved, retain) {
                (false, false) => Selection::Reply,
                (true, false) => Selection::Saved,
                (false, true) => Selection::TestReply,
                (true, true) => Selection::TestSaved,
            };
        }
    }
}

#[cfg(test)]
#[test]
fn settled_selection_invocations_restore_parent_on_exit_and_unwind() {
    let mut s = Session::new();
    let bad = s.lower_text("Part[{1},3]").unwrap();
    assert_eq!(s.failed_selection(bad.clone()), bad);
    let ((), failed) = s.selection_result(|s| {
        let (answer, inner) = s.selection_result(|s| s.failed_selection(bad.clone()));
        assert_eq!(inner, Selection::Failed);
        assert_eq!(answer, bad);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            s.selection_result(|s| {
                s.failed_selection(bad.clone());
                panic!("callback interrupted");
            });
        }));
        assert!(unwound.is_err());
    });
    assert_eq!(failed, Selection::Ordinary);
    assert_eq!(
        s.selection_result(|s| {
            s.failed_selection(bad);
            assert_eq!(s.selection_result(|_| ()).1, Selection::Ordinary);
        })
        .1,
        Selection::Failed
    );
    assert!(s.engine.debug.selection.is_none());
}
