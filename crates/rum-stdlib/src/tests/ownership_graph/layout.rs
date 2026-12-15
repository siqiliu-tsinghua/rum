//! The permanent selector is part of the measured sources. The literal
//! inventory must reject stale coordinates without any rehearsal offsets.
use super::evidence;

#[test]
fn relocated_coordinates_still_require_each_site_and_macro_end() {
    const API: &str = "crates/rum-runtime/src/runtime/session/session_api.rs";
    let hosts = evidence::lines(include_str!("inventory/host_payloads.tsv"));
    let mut moved = 0;
    for (index, row) in hosts.iter().enumerate() {
        if row.contains(API) {
            // The old with_config body occupied two more lines.
            let mut stale = hosts.clone();
            let mut columns: Vec<_> = row.split('\t').map(str::to_owned).collect();
            columns[2] = (columns[2].parse::<usize>().unwrap() + 2).to_string();
            stale[index] = columns.join("\t");
            assert!(evidence::compare(&hosts, &stale).is_err());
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
            row.contains(API) && row.ends_with("563\t21\tunexpanded macro vec! (ends at 566:22)")
        })
        .unwrap();
    *site = site.replace("566:22", "568:22");
    assert!(evidence::compare(&macros, &wrong_end).is_err());
}
