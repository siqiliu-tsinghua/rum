//! A join after classifying construction independently. The retention
//! checker still owns its own census, promotions and coverage tests.
use super::index;
use std::collections::BTreeMap;

#[test]
fn existing_retention_obligations_stay_disjoint_and_pending() {
    let obligations = include_str!("../retention_closure/inventory/obligations.tsv");
    let residual = include_str!("../retention_closure/inventory/projectable.tsv");
    let mut classes = BTreeMap::new();
    for line in obligations.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        if fields[2] != "Candidate" {
            assert_eq!(fields[3], "Pending");
            assert!(classes.insert(fields[1], fields[2]).is_none());
        }
    }
    for line in residual.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields[1], "ProjectablePending");
        assert!(classes.insert(fields[0], fields[1]).is_none());
    }
    let sites = index::sites();
    let mut joined = BTreeMap::<_, Vec<_>>::new();
    for name in index::incremental_names(&sites) {
        joined.entry(classes[name]).or_default().push(name);
    }
    assert_eq!(joined.len(), 3);
    assert_eq!(joined["Unsplit"].len(), 147);
    assert_eq!(
        joined["Unsettled"],
        ["Nest", "RegisterExceptionType", "SyntaxInformation"]
    );
    assert_eq!(
        joined["ProjectablePending"],
        [
            "$ContextPath",
            "$MessageList",
            "$Packages",
            "$Path",
            "DownValues",
            "Off",
            "On",
            "Options",
            "OwnValues",
            "PackageScope",
            "Print",
            "Public",
            "ReleaseHold",
            "SubValues",
            "ToExpression",
            "UpValues",
        ]
    );
}
