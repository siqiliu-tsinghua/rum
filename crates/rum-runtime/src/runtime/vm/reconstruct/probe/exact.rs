//! Observe actual MatchPrepared issue, argument scans and interrupt loads in unit tests.
use crate::runtime::Session;
use std::cell::RefCell;

#[derive(Default, Debug)]
pub(in crate::runtime) struct Counts {
    pub scans: usize,
    pub raw: Vec<bool>,
    pub admissions: usize,
    pub polls: Vec<usize>,
}

#[derive(Default)]
struct Observer {
    counts: Counts,
    active: bool,
    at_prepare: Option<fn(&mut Session)>,
    cancel: Option<usize>,
}

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

pub(in crate::runtime) fn observe<T>(
    at_prepare: Option<fn(&mut Session)>,
    cancel: Option<usize>,
    run: impl FnOnce() -> T,
) -> (T, Counts) {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.take();
        }
    }
    let _restore = Restore;
    let old = OBSERVER.replace(Some(Observer {
        at_prepare,
        cancel,
        ..Observer::default()
    }));
    assert!(old.is_none());
    (run(), OBSERVER.take().unwrap().counts)
}

pub(in crate::runtime::vm) fn prepared(s: &mut Session, eligible: bool) {
    OBSERVER.with_borrow_mut(|o| {
        if let Some(o) = o {
            o.active = true;
            o.counts.raw.push(eligible);
            o.counts.polls.push(0);
            if let Some(f) = o.at_prepare {
                f(s);
            }
        }
    });
}

pub(in crate::runtime::vm) fn poll(s: &Session) {
    OBSERVER.with_borrow_mut(|o| {
        if let Some(o) = o {
            if o.active {
                let n = o.counts.polls.last_mut().unwrap();
                *n += 1;
                if o.cancel == Some(0) || o.cancel == Some(*n) {
                    o.active = false;
                    assert!(s.interrupt_armed);
                    if o.cancel != Some(0) {
                        s.request_cancel_handle().cancel();
                    }
                }
            }
        }
    });
}

pub(super) fn boolean() {
    OBSERVER.with_borrow_mut(|o| {
        if let Some(o) = o {
            o.active = false;
        }
    });
}

pub(in crate::runtime::vm) fn issued(s: &Session, exact: bool) {
    OBSERVER.with_borrow_mut(|o| {
        if let Some(o) = o {
            o.counts.admissions += usize::from(exact);
            if o.cancel == Some(0) {
                s.request_cancel_handle().cancel();
            }
        }
    });
}

pub(in crate::runtime::vm) fn scan() {
    OBSERVER.with_borrow_mut(|o| {
        if let Some(o) = o {
            o.counts.scans += 1;
        }
    });
}
