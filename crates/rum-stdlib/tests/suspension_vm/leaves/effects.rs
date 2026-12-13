use super::*;

fn failed(s: &mut Session, source: &str, symbol: &str, tag: &str) {
    let response = s.eval_request(source).unwrap();
    assert_eq!(response.value, Expr::system_symbol("$Failed"), "{source}");
    assert_eq!(response.messages.len(), 1, "{source}");
    let message = &response.messages[0];
    assert_eq!(
        (message.symbol.as_str(), message.tag.as_str()),
        (symbol, tag),
        "{source}"
    );
    assert!(response.prints.is_empty());
    assert!(s.pending_input_request().is_none());
}

#[test]
fn codec_errors_do_not_parse_options_as_guest_work() {
    let mut s = session(true);
    for head in ["StringLines", "ToHexString", "StringReverse"] {
        residual(&mut s, &format!("{head}[]"), head, "argx");
    }
    for (head, tag) in [
        ("FromJson", "json"),
        ("FromYaml", "yaml"),
        ("FromToml", "toml"),
        ("FromCsv", "csv"),
        ("FromIni", "ini"),
    ] {
        failed(&mut s, &format!("{head}[]"), head, tag);
    }
    failed(
        &mut s,
        r#"ToJson[1,"Indent":>InputString[]]"#,
        "ToJson",
        "json",
    );
    failed(&mut s, r#"FromHexString["zz"]"#, "FromHexString", "hex");
}

#[test]
fn digest_routes_do_not_install_handlers() {
    let mut bare = Session::new_suspension_vm();
    let mut installed = session(true);
    for head in ["Hash", "Crc32", "Sha1", "Sha256", "Sha512", "Md5"] {
        let source = format!(r#"System`{head}["abc"]"#);
        let call = bare.lower_text(&source).unwrap();
        let uninstalled = bare.eval_request(&source).unwrap();
        assert_eq!(uninstalled.value, call);
        assert!(uninstalled.messages.is_empty());
        let answer = installed.eval_request(&source).unwrap();
        assert!(answer.messages.is_empty());
        #[cfg(feature = "hash")]
        assert_ne!(answer.value, call, "{head}");
        #[cfg(not(feature = "hash"))]
        assert_eq!(answer.value, call, "{head}");
    }
    assert_eq!(
        installed
            .eval_request(r#"ToHexString["abc"]"#)
            .unwrap()
            .value,
        text("616263")
    );
    #[cfg(feature = "hash")]
    {
        residual(&mut installed, "Hash[]", "Hash", "argtu");
        failed(&mut installed, r#"Sha256["abc","bad"]"#, "Sha256", "format");
    }
}

#[test]
fn session_leaves_preserve_hold_and_invalid_forms() {
    let mut s = session(true);
    for (call, name, tag) in [
        ("AbsoluteTime[0]", "AbsoluteTime", "argx"),
        ("DateList[]", "DateList", "argx"),
        ("Definition[]", "Definition", "argx"),
        ("ExceptionTypes[1]", "ExceptionTypes", "argx"),
        ("FindFile[]", "FindFile", "argx"),
        ("ParentDirectory[]", "ParentDirectory", "argx"),
        ("RandomBytes[]", "RandomBytes", "argx"),
        ("Save[]", "Save", "argtu"),
        ("Unique[1,2,3]", "Unique", "argtu"),
    ] {
        residual(&mut s, call, name, tag);
    }
    for source in [
        "ByteCount[]",
        "MemoryInUse[1]",
        "Failsafe[]",
        "TerminatedEvaluation[1]",
    ] {
        let done = s.eval_request(source).unwrap();
        assert_eq!(done.value, s.lower_text(source).unwrap(), "{source}");
        assert_eq!(done.termination, None);
        assert!(done.messages.is_empty());
    }
    compare(
        "CheckArguments[f[InputString[]],1]",
        &[],
        Expr::system_symbol("True"),
    );
}

#[test]
fn denied_capabilities_precede_provider_access_and_handler_errors() {
    let mut s = session(true);
    s.set_entropy_source(None);
    s.set_file_io(None);
    let allowed = s.capability_policy();
    s.set_capability_policy(CapabilityPolicy::allow([
        Capability::Pure,
        Capability::Interactive,
    ]));
    let files = [
        r#"FindFile["absent.rum"]"#,
        "FileNames[]",
        r#"Save["out.rum",InputString[]]"#,
    ];
    let entropy = ["RandomBytes[4]", "RandomPassword[4]", "ReseedRandom[]"];
    for source in files.into_iter().chain(entropy).chain([
        "MemoryInUse[]",
        "MaxMemoryUsed[]",
        "AbsoluteTime[]",
        "RandomBytes[]",
        "FindFile[]",
    ]) {
        failed(&mut s, source, "General", "sandbox");
    }
    residual(&mut s, "DateString[]", "DateString", "argx");
    assert_eq!(
        s.eval_request(r#"ParentDirectory["a/b"]"#).unwrap().value,
        Expr::string(format!("a{}", std::path::MAIN_SEPARATOR))
    );
    s.set_capability_policy(allowed);
    for source in entropy {
        failed(&mut s, source, "General", "noentropy");
    }
    for source in files {
        failed(&mut s, source, "General", "noio");
    }
}

#[test]
fn trials_restore_policy_and_draws_and_limits_precede_entropy() {
    let mut s = session(true);
    s.set_entropy_source(None);
    s.set_file_io(None);
    let before = s.capability_policy();
    let probe = s.eval_request(r#"ValueQ[Save["out.rum",x]]"#).unwrap();
    assert_eq!(probe.value, Expr::system_symbol("False"));
    assert!(probe.messages.is_empty());
    assert_eq!(s.capability_policy(), before);
    failed(&mut s, r#"Save["out.rum",x]"#, "General", "noio");
    let draw = s.eval_request("SeedRandom[123]; RandomString[20]").unwrap();
    let trial = s
        .eval_request("SeedRandom[123]; ValueQ[RandomString[20]]; RandomString[20]")
        .unwrap();
    assert_eq!(trial.value, draw.value);
    assert!(trial.messages.is_empty());
    let mut limits = s.resource_limits();
    limits.generated_element_limit = 4;
    s.set_resource_limits(limits);
    let limited = s.eval_request("RandomBytes[5]").unwrap();
    assert_eq!(
        limited.termination,
        Some(rum_runtime::EvalTerminationReason::GeneratedElementLimit)
    );
    assert_eq!(limited.messages.len(), 1);
    assert_eq!(limited.messages[0].tag, "reslim");
    failed(&mut s, "RandomBytes[4]", "General", "noentropy");
}

#[test]
fn session_operands_and_produced_syntax_return_in_order() {
    let pair = r#"InputString["first"],InputString["second"]"#;
    two_reads(
        &format!("FileNameTake[FileNameJoin[{{{pair}}}]]"),
        text("8"),
    );
    two_reads(
        &format!("RandomChoice[Unevaluated[{{{{{pair}}}}}]]"),
        list(vec![text("12"), text("8")]),
    );
    two_reads(
        &format!("ArgumentsOptions[f[{pair}],2]"),
        list(vec![list(vec![text("12"), text("8")]), list(vec![])]),
    );
}

#[test]
fn codec_operands_resume_in_order_before_encoding() {
    two_reads(
        r#"ToJson[StringReverse[{InputString["first"],InputString["second"]}]]"#,
        text(r#"["21","8"]"#),
    );
    #[cfg(feature = "hash")]
    two_reads(
        r#"Crc32[StringJoin[InputString["first"],"34567",InputString["second"],"9"]]"#,
        int(3_421_780_262),
    );
}
