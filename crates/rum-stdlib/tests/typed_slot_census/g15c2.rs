//! G15-C2 records the profiled prepared consumer, constructed by its cold helper.
use super::{
    classify::Report,
    receipts::{RECEIPTS, rows},
    scan::Population,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn transitions(report: &Report) -> Result<(), String> {
    let receipts = rows(RECEIPTS);
    let by_id: BTreeMap<_, _> = receipts.iter().map(|row| (row[1], row)).collect();
    let expected_frames = BTreeSet::from(["FG15C2Prepared"]);
    let owned = |kind| {
        receipts
            .iter()
            .filter(|row| row[0] == kind && row[2] == "G15-C2")
            .map(|row| row[1])
            .collect::<BTreeSet<_>>()
    };
    if owned("F") != expected_frames || !owned("M").is_empty() {
        return Err("G15-C2: exactly one frame receipt and no insertion receipt required".into());
    }
    let old = by_id["FG15C2Prepared"];
    if old[3] != "retired-D2"
        || old[7] != "production"
        || old[8] != "F0275P"
        || by_id["F0275P"][3] != "retired-D2"
        || by_id["D2Profile"][6] != "application_arguments"
        || report.frames.iter().any(|f| f.identity == old[4])
    {
        return Err("G15-C2: profiled dispatch transition absent".into());
    }
    // The VM has one argument operation and credits its profile at transfer.
    // Check the two live typed endpoints of prepared definition dispatch.
    for (id, input) in [("F0257", "Expr"), ("F0276", "Option<Expr>")] {
        if !report.frames.iter().any(|f| {
            f.identity == by_id[id][4]
                && f.population == Population::Production
                && f.kind == "TypedFrame"
                && f.input.replace(' ', "") == input
                && f.output == "Expr"
        }) {
            return Err(format!("G15-C2: missing {id} {input} -> Expr"));
        }
    }
    if owned("Stage") != BTreeSet::from(["G15-C2"])
        || by_id["G15-C2"][3] != "implemented"
        || by_id["G15-C2"][7] != "production"
        || by_id["G15-C2"][8] != "FG15C2Prepared"
    {
        return Err("G15-C2: exact prepared-consumer typing stage receipt required".into());
    }
    println!(
        "G15-C2 TYPING retired=1 insertions=0; VM argument transfer; global modes unchanged; semantic C2/S10 closure not claimed"
    );
    Ok(())
}
