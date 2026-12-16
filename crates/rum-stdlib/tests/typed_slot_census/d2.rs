//! The original owners and anchors stay in the ledger, even for retired
//! stages. Check both halves of every transition against parsed source.
use super::{
    classify::Report,
    receipts::{RECEIPTS, rows, use_identity},
    scan::{Facts, Population},
};
use std::collections::{BTreeMap, BTreeSet};

type Uses<'a> = BTreeMap<String, &'a super::scan::Use>;

pub(super) fn transitions(facts: &Facts, report: &Report) -> Result<(), String> {
    let uses = facts.uses.iter().map(|s| (use_identity(s), s)).collect();
    check(facts, report, &uses)
}

pub(super) fn check(facts: &Facts, report: &Report, uses: &Uses<'_>) -> Result<(), String> {
    let receipts = rows(RECEIPTS);
    let by_id: BTreeMap<_, _> = receipts.iter().map(|row| (row[1], row)).collect();
    let mut retired = BTreeMap::new();
    for i in 0..24 {
        let stage = if i < 8 { "S41" } else { "S42" };
        retired.insert(format!("F{:04}", 78 + i), (stage, "FD2"));
        retired.insert(format!("M{:04}", 75 + i), (stage, "MD2"));
    }
    for (id, stage, successor) in [
        ("F0207", "S14", "D2Auto"),
        ("M0284", "S14", "D2Auto"),
        ("F0244", "S5", "D2Own"),
        ("M0245", "S5", "D2Own"),
        ("F0277", "S3", "D2Guard"),
        ("M0285", "S3", "D2Guard"),
        ("F0272", "S3", "D2Arguments"),
        ("M0279", "S3", "D2Arguments"),
        ("T0025", "S3", "D2Matcher"),
        ("F0570", "S3", "D2Matcher"),
        ("F0275P", "S3", "D2Definition"),
        ("T0026", "S3", "D2Definition"),
        ("M0602", "S3", "D2LhsRepeat"),
        ("M0604", "S3", "D2LhsContinue"),
        ("M0603", "S3", "D2Dispatch"),
        ("M0605", "S3", "D2Resumed"),
        ("FG15C2Prepared", "G15-C2", "D2Profile"),
        ("F0274", "S3", "D2Head"),
        ("M0601", "S3", "D2Head"),
        ("T0024", "S3", "D2Head"),
        ("F0526", "S3", "D2Evaluate"),
        ("M0606", "S3", "D2Evaluate"),
        ("F0527", "S3", "D2Wake0"),
        ("M0607", "S3", "D2Wake1"),
        ("FG15C1VmInput", "StageB", "D2Park"),
        ("MStageBVmInput", "StageB", "D2Park"),
        ("MStageC6RetireChild", "StageC6", "D2Detach"),
        ("MStageC6RetireDirectInput", "StageC6", "D2Observe"),
    ] {
        retired.insert(id.to_owned(), (stage, successor));
    }
    let actual: BTreeSet<_> = receipts
        .iter()
        .filter(|r| r[3] == "retired-D2")
        .map(|r| r[1])
        .collect();
    if actual != retired.keys().map(String::as_str).collect() {
        return Err(format!("D2: unapproved retirement set {actual:?}"));
    }
    let mut live: BTreeSet<_> = retired
        .values()
        .map(|(_, id)| *id)
        .filter(|id| id.starts_with("D2"))
        .collect();
    // Resume after either the application plan or the option cursor.
    live.insert("D2ResumedDirect");
    if live
        != receipts
            .iter()
            .filter(|row| row[0] == "Successor")
            .map(|row| row[1])
            .collect()
    {
        return Err("D2: successor inventory differs".into());
    }
    for next in live {
        let row = by_id[next];
        if row[2] != "D2"
            || row[3] != "live"
            || row[7] != "production"
            || !uses.get(row[4]).is_some_and(|s| {
                s.population == Population::Production && s.site.file == row[5] && s.name == row[6]
            })
        {
            return Err(format!("D2: missing live VM operation {next}"));
        }
    }
    for (id, (stage, next)) in retired {
        let row = by_id[id.as_str()];
        if row[2] != stage
            || row[7] != "production"
            || report.frames.iter().any(|f| f.identity == row[4])
            || uses.contains_key(row[4])
        {
            return Err(format!("{id}: D2 retirement not proved"));
        }
        let successor = by_id
            .get(next)
            .ok_or_else(|| format!("{id}: missing successor {next}"))?;
        if successor[2] != "D2" || successor[7] != "production" {
            return Err(format!("{id}: successor {next} changed owner"));
        }
        println!("D2 retired {id} from {stage} -> {next} {}", successor[4]);
    }
    let frame = by_id["FD2"];
    if frame[3] != "typed"
        || frame[8] != "MD2"
        || !report.frames.iter().any(|f| {
            f.identity == frame[4]
                && f.kind == "TypedFrame"
                && f.name == "FeedbackAnswer"
                && f.input == "Expr"
                && f.output == "Expr"
                && f.population == Population::Production
        })
    {
        return Err("FD2: feedback input/output mismatch".into());
    }
    let insertion = by_id["MD2"];
    if insertion[3] != "typed"
        || insertion[8] != "FD2"
        || !uses.get(insertion[4]).is_some_and(|s| {
            s.population == Population::Production && super::witnessed::insertion(facts, s)
        })
    {
        return Err("MD2: witnessed typed insertion absent".into());
    }
    Ok(())
}
