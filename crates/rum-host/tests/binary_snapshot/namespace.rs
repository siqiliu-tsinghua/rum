use super::*;
use rum_host::HostConfig;

#[test]
fn saved_package_prefixes_merge_into_the_configured_target_path() {
    let mut source = HostSession::builder()
        .with_config(HostConfig::default().with_package_search_paths(["source-root"]))
        .build();
    for form in [
        r#"BeginPackage["Zed`"]"#,
        "z=4",
        "EndPackage[]",
        r#"BeginPackage["Alpha`"]"#,
        "a=3",
        "EndPackage[]",
        r#"BeginPackage["Unused`"]"#,
        "EndPackage[]",
        r#"Begin["Unrelated`"]"#,
    ] {
        value(&mut source, form);
    }
    let bytes = source.snapshot_to_bytes().unwrap();
    let config = HostConfig::default()
        .with_current_context("Target`")
        .with_context_path(["System`", "Zed`", "Target`"])
        .with_package_search_paths(["target-root"]);
    let mut target = HostSession::builder().with_config(config.clone()).build();
    value(&mut target, r#"Begin["Old`"]"#);
    let before = target.configuration();
    failure(
        target.restore_from_bytes(b"").unwrap_err(),
        "snapshot restore failed: truncated image",
    );
    assert_eq!(target.configuration(), before);
    target.restore_from_bytes(&bytes).unwrap();
    let expected = config
        .clone()
        .with_context_path(["Alpha`", "Zed`", "System`", "Target`"]);
    assert_eq!(target.configuration(), expected);
    assert_eq!(value(&mut target, "a+z"), "7");
    assert_eq!(
        value(&mut target, "{$Context,$Packages,$Path}"),
        r#"List["Target`", List["Alpha`", "Zed`"], List["target-root"]]"#
    );
    target.reset();
    assert_eq!(target.configuration(), config);
}

#[test]
fn generated_names_keep_their_high_water_and_reservations_while_random_restarts() {
    let mut source = HostSession::new();
    assert_eq!(value(&mut source, "Unique[]"), "$1");
    assert_eq!(value(&mut source, "Unique[x]"), "x$2");
    value(&mut source, "x$3=99");
    value(&mut source, "SeedRandom[13];RandomInteger[100000]");
    let bytes = source.snapshot_to_bytes().unwrap();
    let draw = "RandomInteger[100000]";
    let initial = value(&mut HostSession::new(), draw);
    assert_ne!(value(&mut source, draw), initial);
    let mut target = HostSession::new();
    value(&mut target, "SeedRandom[90];RandomInteger[100000]");
    for _ in 0..2 {
        target.restore_from_bytes(&bytes).unwrap();
        assert_eq!(target.snapshot_to_bytes().unwrap(), bytes);
        assert_eq!(value(&mut target, draw), initial);
        assert_eq!(value(&mut target, "Unique[x]"), "x$4");
        assert_eq!(value(&mut target, "x$3"), "99");
    }
}
