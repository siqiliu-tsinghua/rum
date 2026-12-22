//! The VM reference is a fresh, directly answered execution of the same subject.
use super::{MODES, control};
use crate::oracle::{
    descriptors::{self, Checks, Fixture, NativeRows},
    frozen::digest,
    support::{faults, session},
};
use std::panic::{UnwindSafe, catch_unwind};

fn compare(direct: &NativeRows, paused: &NativeRows, enabled: bool) -> Result<(), String> {
    if enabled && !direct.iter().any(|(_, counts)| counts[0] > 0) {
        return Err("direct VM recorded no completed calls".into());
    }
    if !enabled && !direct.is_empty() {
        return Err(format!("disabled VM recorded {direct:?}"));
    }
    if direct != paused {
        return Err(format!("direct={direct:?} paused={paused:?}"));
    }
    Ok(())
}

// Symbol and SymbolText IDs are process-local interner offsets. Keep
// identity, context, name, native row order, source and every counter. The
// live delivery comparison still compares the original vectors exactly.
fn native_key(rows: &NativeRows) -> String {
    let mut data = format!("{rows:?}");
    for (start, end) in [
        ("Symbol { id: ", ", identity: "),
        ("SymbolText { id: ", ", context: "),
    ] {
        let mut offset = 0;
        while let Some(index) = data[offset..].find(start) {
            let begin = offset + index + start.len();
            let digits = data[begin..].bytes().take_while(u8::is_ascii_digit).count();
            if digits != 0 && data[begin + digits..].starts_with(end) {
                data.replace_range(begin..begin + digits, "#");
            }
            offset = begin;
        }
    }
    data
}

// One digest covers the native ten-field union (required equal on both
// deliveries) and both D1 legacy views, including their different outcomes.
fn pin(
    mode: &str,
    f: &Fixture,
    direct: &NativeRows,
    queued: &rum_runtime::LogicalProfileSnapshot,
    paused: &rum_runtime::LogicalProfileSnapshot,
) -> Result<(), String> {
    use std::{collections::BTreeMap, sync::OnceLock};
    static RECORDS: OnceLock<BTreeMap<&str, &str>> = OnceLock::new();
    let records = RECORDS.get_or_init(|| {
        let text = include_str!("../../inventory/d1-logical-profiles.tsv");
        let rows = text
            .lines()
            .map(|row| row.rsplit_once('\t').unwrap())
            .collect::<BTreeMap<_, _>>();
        assert_eq!(rows.len(), text.lines().count(), "duplicate D1 profile key");
        assert_eq!(rows.len(), 62 * MODES.len());
        rows
    });
    let key = format!("{mode}\t{}\t{}", f.id, f.profile_trace);
    let hash = digest(&format!(
        "{}:{}:{}",
        digest(&native_key(direct)),
        digest(&format!("{:?}", queued.logical)),
        digest(&format!("{:?}", paused.logical))
    ));
    if records.get(key.as_str()).copied() == Some(hash.as_str()) {
        Ok(())
    } else {
        Err(format!(
            "D1 profile drift {key}, got {hash}\t{direct:?}\t{:?}\t{:?}",
            queued.logical, paused.logical
        ))
    }
}

fn native(f: &Fixture, mode: &str) -> Result<usize, String> {
    let sample = |queued| {
        catch_unwind(|| {
            f.native_profile(queued, || {
                let subject = session::new();
                assert!(subject.vm_pause_handle().is_some());
                subject
            })
        })
        .map_err(|_| format!("queued={queued} subject panicked"))?
        .map(|(_, rows, snapshot)| (rows, snapshot))
        .map_err(|e| format!("queued={queued} {e:?}"))
    };
    let [direct, paused] = [true, false].map(sample);
    let ((direct, q), (paused, r)) = (direct?, paused?);
    let enabled = mode != "disabled";
    compare(&direct, &paused, enabled)?;
    if !enabled {
        for (delivery, snapshot) in [("queued", &q), ("resumed", &r)] {
            if snapshot.maps.is_empty() || snapshot.maps.values().any(|&size| size != 0) {
                return Err(format!("disabled {delivery} storage: {:?}", snapshot.maps));
            }
        }
    }
    pin(mode, f, &direct, &q, &r)?;

    // This control runs a user definition, so even lexical-only rows carry
    // the symbol identity that must survive interner-offset normalization.
    if enabled && f.id == "lp06.status.projection_return" {
        let mut changed = paused.clone();
        changed[0].1[1] += 1;
        // Two agreeing deliveries can still share the same wrong counters.
        assert!(compare(&changed, &changed, enabled).is_ok());
        assert!(pin(mode, f, &changed, &q, &r).is_err());
        assert!(compare(&direct, &changed, enabled).is_err());
        changed.remove(0);
        assert!(compare(&direct, &changed, enabled).is_err());
        let mut renamed = paused.clone();
        let key = renamed
            .iter_mut()
            .map(|(key, _)| key)
            .find(|key| key.contains("SymbolText {"))
            .ok_or("control lacks a symbol-bearing row")?;
        *key = key.replacen("name: ", "name: changed", 1);
        assert!(pin(mode, f, &renamed, &q, &r).is_err());
        let mut dropped = q.clone();
        assert!(dropped.logical.pop_first().is_some());
        assert!(pin(mode, f, &direct, &dropped, &r).is_err());
        let mut dropped = r.clone();
        assert!(dropped.logical.pop_first().is_some());
        assert!(pin(mode, f, &direct, &q, &dropped).is_err());
        println!(
            "LP06 VM CONTROL changed-outcome RED dropped-row RED changed-symbol RED dropped-key RED"
        );
    }
    Ok(direct.len())
}

#[derive(Default)]
struct Results {
    cases: usize,
    profiles: usize,
    language: usize,
}

impl Results {
    fn check(&mut self, f: &Fixture, mode: &str, language: impl FnOnce() + UnwindSafe) {
        // A failed setup, delivery or language assertion remains a gate failure.
        // Finish the independent observations so its name cannot mask later cases.
        let profile = native(f, mode);
        let language_ok = catch_unwind(language).is_ok();
        let result = match profile {
            Ok(rows) => {
                self.profiles += 1;
                format!("SAME rows={rows}")
            }
            Err(reason) => format!("FAILED {reason}"),
        };
        self.cases += 1;
        self.language += usize::from(language_ok);
        println!(
            "LP06 VM CASE {} {mode} trace={} profile={result} language={}",
            f.id,
            f.profile_trace,
            if language_ok { "PASS" } else { "FAILED" }
        );
    }
}

pub(super) fn run(mode: &str) {
    let mut results = Results::default();
    for mut f in control::guest_fixtures() {
        for trace in [false, true] {
            f.profile_trace = trace;
            results.check(&f, mode, || {
                descriptors::accept(&f, Checks::ALL)
                    .unwrap_or_else(|e| panic!("{} {mode} trace={trace}: {e:?}", f.id));
            });
        }
    }
    faults::assert_all();
    let Results {
        cases,
        profiles,
        language,
    } = results;
    println!("LP06 VM {mode} profiles_equal={profiles}/{cases} language_equal={language}/{cases}");
    assert_eq!(cases, 62);
    assert_eq!((profiles, language), (cases, cases), "VM {mode}");
}
