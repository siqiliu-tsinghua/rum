//! The literal inventory must reject stale coordinates after a source move.
use super::evidence;

#[test]
fn relocated_coordinates_still_require_each_site_and_macro_end() {
    const API: &str = "crates/rum-runtime/src/runtime/session/session_api.rs";
    let hosts = evidence::lines(include_str!("inventory/host_payloads.tsv"));
    let mut moved = 0;
    for (index, row) in hosts.iter().enumerate() {
        if row.contains(API) {
            // D1's with_config was two lines shorter. Reject drift either way.
            let mut columns: Vec<_> = row.split('\t').map(str::to_owned).collect();
            let line = columns[2].parse::<usize>().unwrap();
            for displaced in [line - 2, line + 2] {
                let mut stale = hosts.clone();
                columns[2] = displaced.to_string();
                stale[index] = columns.join("\t");
                assert!(evidence::compare(&hosts, &stale).is_err());
            }
            moved += 1;
        }
    }
    assert_eq!(moved, 5);

    let attributes = evidence::lines(include_str!("inventory/unknown_attributes.tsv"));
    let mut incomplete = attributes.clone();
    let observer = incomplete
        .iter()
        .position(|row| {
            row.contains("/runtime/vm/mod.rs\t19\t1\t") && row.contains("test-continuation-slots")
        })
        .unwrap();
    incomplete.remove(observer);
    assert!(evidence::compare(&attributes, &incomplete).is_err());

    let macros = evidence::lines(include_str!("inventory/unknown_macros.tsv"));
    let mut wrong_end = macros.clone();
    let site = wrong_end
        .iter_mut()
        .find(|row| {
            row.contains(API) && row.ends_with("565\t21\tunexpanded macro vec! (ends at 568:22)")
        })
        .unwrap();
    *site = site.replace("568:22", "566:22");
    assert!(evidence::compare(&macros, &wrong_end).is_err());
}
