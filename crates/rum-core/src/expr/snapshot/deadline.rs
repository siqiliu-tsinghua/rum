use super::*;
use std::sync::mpsc;

#[test]
fn a_busy_interner_obeys_the_original_deadline() {
    let rows = &[("SnapshotWait`", "held", 0)][..];
    let (send, receive) = mpsc::channel();
    let held = symbol_interner().lock().unwrap();
    let waiter = std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_millis(40);
        let result = Symbol::intern_snapshot_symbols((rows, until));
        send.send((result, Instant::now() >= until)).unwrap();
    });
    // Release the mutex even if a regression blocks the waiter.
    let seen = receive.recv_timeout(Duration::from_secs(1));
    let leaked = held.strings.contains("SnapshotWait`");
    drop(held);
    waiter.join().unwrap();
    assert_eq!(seen.unwrap(), (None, true));
    assert!(!leaked);
    assert!(Symbol::intern_snapshot_symbols((rows, Instant::now())).is_none());
    assert!(Symbol::intern_snapshot_symbols(rows).is_some());
}
