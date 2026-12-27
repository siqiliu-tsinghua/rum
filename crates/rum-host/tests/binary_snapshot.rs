//! Public image contract. Exercise the same inputs across the host boundary.
use rum_host::{HostEvalOutcome, HostFailure, HostFailureCode, HostSession};

#[path = "binary_snapshot/lifecycle.rs"]
mod lifecycle;
#[path = "binary_snapshot/namespace.rs"]
mod namespace;

fn value(s: &mut HostSession, source: &str) -> String {
    match s.eval(source) {
        HostEvalOutcome::Success(r) => {
            assert_eq!(r.termination, None, "{source}");
            assert!(r.messages.is_empty(), "{source}: {r:?}");
            assert!(r.prints.is_empty(), "{source}: {r:?}");
            r.value.text
        }
        other => panic!("{source}: {other:?}"),
    }
}

fn failure(f: HostFailure, expected: &str) {
    assert_eq!(f.code, HostFailureCode::Other, "{f:?}");
    assert_eq!(f.message, expected);
    assert_eq!(f.exit_status, None);
    assert_eq!(f.syntax_rendered, None);
    assert!(f.messages.is_empty());
    assert!(f.prints.is_empty());
    assert!(f.trace.is_empty());
    assert!(f.outputs.is_empty());
}

#[test]
fn rejects_source_every_truncation_bad_headers_and_trailing_bytes_atomically() {
    let mut s = HostSession::new();
    assert_eq!(value(&mut s, "keep=11"), "11");
    let before = s.snapshot_to_bytes().unwrap();
    let mut other = HostSession::new();
    value(&mut other, r#"keep=5; leaked=7; leaked::usage="last""#);
    let bytes = other.snapshot_to_bytes().unwrap();
    assert_eq!(&bytes[..12], b"\xffRUMSNAP\x01\0\0\0");
    assert_eq!(&bytes[12..16], &(bytes.len() as u32).to_le_bytes());
    let mut reject = |data: &[u8], reason: &str| {
        failure(
            s.restore_from_bytes(data).unwrap_err(),
            &format!("snapshot restore failed: {reason}"),
        );
        assert_eq!(s.snapshot_to_bytes().unwrap(), before);
    };
    for text in [
        "",
        "  \n",
        "1+",
        "Set[keep, 9]\n",
        "Print[1];InputString[]",
        "keep=99\nThrow[1]",
    ] {
        reject(
            text.as_bytes(),
            if text.len() < 8 {
                "truncated image"
            } else {
                "wrong snapshot magic"
            },
        );
    }
    for end in 0..bytes.len() {
        reject(
            &bytes[..end],
            if end < 16 {
                "truncated image"
            } else {
                "invalid total length"
            },
        );
    }
    for (i, reason) in [
        (1, "wrong snapshot magic"),
        (8, "unknown snapshot version"),
        (11, "unknown snapshot flags"),
        (12, "invalid total length"),
    ] {
        let mut bad = bytes.clone();
        bad[i] ^= 0x80;
        reject(&bad, reason);
    }
    // The complete definitions section is valid. Only the last byte of
    // the last metadata value is malformed, with all lengths intact.
    assert!(bytes.ends_with(b"last"));
    let mut bad = bytes.clone();
    *bad.last_mut().unwrap() = 0xff;
    reject(&bad, "invalid UTF-8");
    let mut trailing = bytes.clone();
    trailing.push(0);
    let total = (trailing.len() as u32).to_le_bytes();
    trailing[12..16].copy_from_slice(&total);
    reject(&trailing, "trailing bytes");
    assert_eq!(value(&mut s, "{keep, leaked}"), "List[11, leaked]");
    assert!(s.message_catalog(Some("leaked::usage")).unwrap().is_empty());
    s.restore_from_bytes(&bytes).unwrap();
    assert_eq!(s.message_catalog(Some("leaked::usage")).unwrap().len(), 1);
    assert_eq!(value(&mut s, "{keep, leaked}"), "List[5, 7]");
}

#[test]
fn binary_preserves_generations_and_unique_and_never_runs_immediate_values_on_import() {
    let mut source = HostSession::new();
    for step in [
        "x=5; old=HoldComplete[x]; alias=old",
        "Remove[x]",
        "x=6; new=HoldComplete[x]",
        "u=Unique[]",
        "z=hook[]",
        "hook[]:=(didRun=1;99)",
    ] {
        value(&mut source, step);
    }
    let bytes = source.snapshot_to_bytes().unwrap();
    let mut target = HostSession::new();
    for _ in 0..2 {
        target.restore_from_bytes(&bytes).unwrap();
        assert_eq!(target.snapshot_to_bytes().unwrap(), bytes);
        assert_eq!(value(&mut target, "SameQ[old,new]"), "False");
        assert_eq!(value(&mut target, "ValueQ[didRun]"), "False");
        assert_eq!(value(&mut target, "SameQ[u,Unique[]]"), "False");
        assert_eq!(value(&mut target, "{SameQ[old,alias],x}"), "List[True, 6]");
        assert_eq!(value(&mut target, "{z,didRun}"), "List[99, 1]");
    }
}

#[test]
fn binary_restores_attached_metadata_default_rules_and_omits_standalone_rows() {
    let mut source = HostSession::new();
    for step in [
        "SetAttributes[f,HoldFirst]",
        "Default[f]=8",
        "f[x_.]:=x+1",
        "Options[f]={opt->17, second:>later}",
        r#"SyntaxInformation[f]={"ArgumentsPattern"->{_}}"#,
        r#"f::usage="kept""#,
        "f::later:=later",
        "$mine=73",
        "SetAttributes[onlyAttribute,Orderless]",
        r#"onlyMessage::usage="omitted""#,
        "Options[onlyOption]={opt->22}",
        r#"SyntaxInformation[onlySyntax]={"ArgumentsPattern"->{_}}"#,
    ] {
        value(&mut source, step);
    }
    let bytes = source.snapshot_to_bytes().unwrap();
    let mut target = HostSession::new();
    target.restore_from_bytes(&bytes).unwrap();
    assert_eq!(
        value(
            &mut target,
            "{Attributes[f],Options[f],SyntaxInformation[f],$mine}"
        ),
        r#"List[List[HoldFirst], List[Rule[opt, 17], RuleDelayed[second, later]], List[Rule["ArgumentsPattern", List[Blank[]]]], 73]"#
    );
    assert_eq!(
        value(&mut target, "{Default[Plus],Default[Times],Default[f],f[]}"),
        "List[0, 1, 8, 9]"
    );
    for (key, delayed) in [("f::usage", false), ("f::later", true)] {
        let templates = source.message_catalog(Some(key)).unwrap();
        assert_eq!(templates.len(), 1);
        assert_eq!(templates[0].delayed, delayed);
        assert_eq!(target.message_catalog(Some(key)), Some(templates));
    }
    assert_eq!(
        value(
            &mut target,
            "{Attributes[onlyAttribute],Options[onlyOption],SyntaxInformation[onlySyntax]}"
        ),
        "List[List[], List[], List[]]"
    );
    assert_eq!(
        source
            .message_catalog(Some("onlyMessage::usage"))
            .unwrap()
            .len(),
        1
    );
    assert!(
        target
            .message_catalog(Some("onlyMessage::usage"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn sealed_private_state_returns_to_registration_and_dynamic_initializers_fail_export() {
    let mut s = HostSession::new();
    let unit =
        r#"DefinePackage["Counter`",Public[{set,get}],state=0;set[x_]:=state=x;get[]:=state]"#;
    assert_eq!(value(&mut s, unit), r#""Counter`""#);
    assert_eq!(value(&mut s, "Counter`set[42];Counter`get[]"), "42");
    let bytes = s.snapshot_to_bytes().unwrap();
    s.restore_from_bytes(&bytes).unwrap();
    assert_eq!(value(&mut s, "Counter`get[]"), "0");
    assert_eq!(value(&mut s, "Counter`Private`state=11;Counter`get[]"), "0");
    assert_eq!(value(&mut s, "Counter`set[9];Counter`get[]"), "9");

    let mut dynamic = HostSession::new();
    value(&mut dynamic, "seed=4");
    value(&mut dynamic, &unit.replace("state=0", "state=Global`seed"));
    assert_eq!(value(&mut dynamic, "Counter`get[]"), "4");
    value(&mut dynamic, "Counter`set[42];seed=8");
    let before = dynamic.definitions();
    failure(
        dynamic.snapshot_to_bytes().unwrap_err(),
        "snapshot export failed: dynamic package initializer",
    );
    assert_eq!(dynamic.definitions(), before);
    assert_eq!(value(&mut dynamic, "{Counter`get[],seed}"), "List[42, 8]");
}

#[test]
fn delayed_values_guards_and_frozen_patterns_keep_their_dispatch_order() {
    let mut s = HostSession::new();
    for form in [
        "immediate=5",
        "delayed:=immediate /; live",
        "f[x_]:=first[x] /; MatchQ[x,1] /; live",
        "f[x_]:=last[x]",
        "f[2]=12",
        "tag /: g[tag,x_]:=hit[x] /; MatchQ[x,1]",
        "sub[3][x_]:=hit[x] /; MatchQ[x,1]",
        "live=True",
        "rec[p]=41",
        "p=8",
    ] {
        value(&mut s, form);
    }
    let bytes = s.snapshot_to_bytes().unwrap();
    let mut target = HostSession::new();
    target.restore_from_bytes(&bytes).unwrap();
    assert_eq!(target.definitions(), s.definitions());
    assert_eq!(
        value(
            &mut target,
            "{immediate,delayed,f[1],f[2],f[3],g[tag,1],g[tag,4],sub[3][1],sub[3][4],rec[8]}"
        ),
        "List[5, 5, first[1], 12, last[3], hit[1], g[tag, 4], hit[1], sub[3][4], rec[8]]"
    );
    value(&mut target, "Clear[p]; live=False");
    assert_eq!(
        value(&mut target, "{delayed,f[1],rec[p]}"),
        "List[delayed, last[1], 41]"
    );
}

#[test]
fn export_rejects_orphaned_seals_without_losing_the_live_session() {
    let mut s = HostSession::new();
    let unit =
        r#"DefinePackage["Seal`",Public[{make}],SetAttributes[tag,Protected];make[x_]:=tag[x]]"#;
    value(&mut s, unit);
    assert_eq!(value(&mut s, "saved=Seal`make[11]"), "Seal`Private`tag[11]");
    s.snapshot_to_bytes().unwrap();
    value(&mut s, unit);
    let before = s.definitions();
    failure(
        s.snapshot_to_bytes().unwrap_err(),
        "snapshot export failed: orphaned sealed symbol",
    );
    assert_eq!(s.definitions(), before);
    assert_eq!(value(&mut s, "SameQ[saved,Seal`make[11]]"), "False");
    value(&mut s, "Clear[saved]");
    s.snapshot_to_bytes().unwrap();
}
