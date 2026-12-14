//! The shipping TSVs use shipping coordinates. Two selector rehearsals
//! insert lines in three sources. Pin the full sources independently of
//! discovery, relocate the expected rows one for one and require every new
//! cfg site. Never filter, edit or deduplicate the discovered graph.
//!
//! Remove these two projections when the selector becomes permanent and
//! the new source coordinates are recorded directly in the TSVs.
use super::evidence;

const API: &str = "crates/rum-runtime/src/runtime/session/session_api.rs";
const STATE: &str = "crates/rum-runtime/src/runtime/session/session_state.rs";
const VM: &str = "crates/rum-runtime/src/runtime/vm/mod.rs";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Layout {
    Shipping,
    Selected,
    PinnedComparison,
}

impl Layout {
    pub(super) fn current() -> Self {
        // FNV-1a over complete LF sources. Unknown layouts get the original
        // strict comparison, never a fresh offset inferred from a mismatch.
        fn stamp(input: &str) -> u64 {
            input
                .bytes()
                .filter(|&b| b != b'\r')
                .fold(0xcbf29ce484222325, |acc, byte| {
                    (acc ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                })
        }
        let api = include_str!("../../../../rum-runtime/src/runtime/session/session_api.rs");
        let state = include_str!("../../../../rum-runtime/src/runtime/session/session_state.rs");
        let vm = include_str!("../../../../rum-runtime/src/runtime/vm/mod.rs");
        match (stamp(api), stamp(state), stamp(vm)) {
            (0x8afd30babbf31ed5, 0x0d14d3085fa7725e, 0x15972086d5465fa6) => Self::Selected,
            (0x8afd30babbf31ed5, 0x0d14d3085fa7725e, 0xb4073ee9356003e3) => Self::PinnedComparison,
            _ => Self::Shipping,
        }
    }

    pub(super) fn relocate(self, rows: &mut [String]) {
        if self == Self::Shipping {
            return;
        }
        for row in rows {
            let mut fields = row.splitn(5, '\t');
            let (Some(kind), Some(file), Some(line), Some(col), Some(site)) = (
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
            ) else {
                continue;
            };
            let line: usize = line.parse().unwrap();
            let delta = match (file, line) {
                (API, 71..) | (STATE, 738..) => 2,
                (VM, 185..) if self == Self::PinnedComparison => 15,
                (VM, 155..) => 6,
                _ => continue,
            };
            // The macro inventory also names its closing delimiter.
            let site = if let Some((start, end)) = site.split_once(" (ends at ") {
                let (last, suffix) = end.split_once(':').unwrap();
                format!(
                    "{start} (ends at {}:{suffix}",
                    last.parse::<usize>().unwrap() + delta
                )
            } else {
                site.to_string()
            };
            *row = format!("{kind}\t{file}\t{}\t{col}\t{site}", line + delta);
        }
    }

    pub(super) fn add_attributes(self, rows: &mut Vec<String>) {
        let sites = [(API, 71, 9), (STATE, 738, 9), (VM, 157, 5), (VM, 193, 5)];
        let count = match self {
            Self::Shipping => 0,
            Self::Selected => 3,
            Self::PinnedComparison => 4,
        };
        for (file, line, column) in &sites[..count] {
            rows.push(format!("UnknownConstruct\t{file}\t{line}\t{column}\tunresolved attribute/expansion cfg (any (test , feature = \"suspension-vm\"))"));
        }
    }
}

#[test]
fn relocated_coordinates_still_require_each_site_and_macro_end() {
    for layout in [Layout::Selected, Layout::PinnedComparison] {
        let mut hosts = evidence::lines(include_str!("inventory/host_payloads.tsv"));
        let original = hosts.clone();
        layout.relocate(&mut hosts);
        assert_eq!(
            hosts.iter().zip(&original).filter(|(a, b)| a != b).count(),
            5
        );
        assert!(evidence::compare(&hosts, &original).is_err());
        let mut projected = evidence::lines(include_str!("inventory/unknown_macros.tsv"));
        layout.relocate(&mut projected);
        assert!(
            projected
                .iter()
                .any(|r| r.ends_with("567\t21\tunexpanded macro vec! (ends at 570:22)"))
        );
        let mut incomplete = projected.clone();
        layout.add_attributes(&mut projected);
        evidence::sort_rows(&mut projected);
        assert!(evidence::compare(&projected, &incomplete).is_err());
        incomplete = projected.clone();
        let site = incomplete
            .iter_mut()
            .find(|s| s.contains(" (ends at 570:22)"))
            .unwrap();
        *site = site.replace("570:22", "568:22");
        assert!(evidence::compare(&projected, &incomplete).is_err());
    }
}
