//! Each line of guests.rum is an independent request. Drive the installed
//! session before and after replacing the binding, including metadata-only
//! symbols and the two declaration markers without a standalone VM slot.
use super::{BuiltinSpec, Growth, Session, installed, unique};
use rum_core::Expr;
use rum_runtime::kernel_api::{
    BoundedDestruction, FileIo, FileIoError, FileIoProvider, FileProbe, FileWriteMode,
    is_system_symbol_name,
};
use rum_runtime::{Capability, CapabilityPolicy, SessionRequestError};
use std::path::{Path, PathBuf};

const SENTINEL: i64 = 7_654_321;

// Exercise enumeration and serialization without any filesystem access.
struct Files;
impl BoundedDestruction for Files {}
impl FileIo for Files {
    fn read_to_string(&self, _: &Path) -> Result<String, FileIoError> {
        panic!("unexpected read")
    }
    fn list_dir(&self, dir: &Path) -> Result<Vec<PathBuf>, FileIoError> {
        Ok(vec![dir.join("item.rum")])
    }
    fn probe(&self, path: &Path) -> FileProbe {
        FileProbe::file(path.to_owned())
    }
    fn write_string(&self, path: &Path, source: &str, _: FileWriteMode) -> Result<(), FileIoError> {
        assert_eq!(path, Path::new("step-zero.rum"));
        assert!(source.contains("Set[x, 4]"));
        Ok(())
    }
}

fn prepare(s: &mut Session, name: &str) {
    let init = match name {
        "AddTo" | "ApplyTo" | "Decrement" | "DivideBy" | "DumpSave" | "Increment" | "Names"
        | "OwnValues" | "PreDecrement" | "PreIncrement" | "Save" | "SubtractFrom" | "TimesBy" => {
            "x=4"
        }
        "AppendTo" | "PrependTo" => "v=<|k->1|>",
        "AssociateTo" => "a=<|k->1|>",
        "KeyDropFrom" => "parts={<|k->1,l->2|>}",
        "DefaultValues" => "Default[f]=7",
        "Definition" | "DownValues" | "Information" => "f[t_]:=t+1",
        "SubValues" => "f[t_][u_]:=t+u",
        "UpValues" => "f/:g[f]=1",
        "Message" | "MessageTags" | "Messages" | "MessageDefinitions" => r#"f::note="item `1`""#,
        "SetOptions" => "Unprotect[StringContainsQ]",
        _ => return,
    };
    assert!(s.eval_request(init).unwrap().messages.is_empty(), "{name}");
}

fn check_symbol(s: &mut Session, name: &str) {
    let value = s.eval_request(name).unwrap().value;
    assert!(
        matches!(value, Expr::Call { head, .. } if is_system_symbol_name(&head, "List")),
        "bare symbol {name}"
    );
}

fn check_marker(s: &mut Session, name: &str, src: &str) {
    let err = s.eval_request(src).unwrap_err().error;
    assert!(
        matches!(err, SessionRequestError::Other { ref message }
        if message.starts_with(&format!("suspension VM: unsupported call {name} "))),
        "{src}: {err:?}"
    );
}

fn canonical(s: &mut Session, spec: &BuiltinSpec, src: &str) {
    let name = spec.name;
    if spec.handler.is_none() {
        return check_symbol(s, name);
    }
    if matches!(name, "Public" | "PackageScope") {
        return check_marker(s, name, src);
    }
    prepare(s, name);
    let result = s
        .eval_request(src)
        .unwrap_or_else(|err| panic!("{src}: {err:?}"));
    let tags: Vec<_> = result
        .messages
        .iter()
        .map(|m| (m.symbol.as_str(), m.tag.as_str()))
        .collect();
    if name == "Message" {
        assert_eq!(tags, [("f", "note")]);
    } else {
        assert!(tags.is_empty(), "{src}: {tags:?}");
    }
    assert_ne!(result.value, s.lower_text(src).unwrap(), "residual {src}");
    assert_ne!(
        result.value,
        Expr::small_integer(SENTINEL),
        "replacement for {src}"
    );
    assert_ne!(result.value, Expr::system_symbol("$Failed"), "{src}");
    match name {
        "DefinePackage" => {
            // The public function calls the package-private helper.
            assert_eq!(
                s.eval_request("StepZero`f[]").unwrap().value,
                Expr::small_integer(42)
            );
        }
        "DefaultValues" | "Definition" | "DownValues" | "SubValues" | "UpValues"
        | "MessageTags" | "Messages" | "MessageDefinitions" => {
            assert!(
                matches!(result.value, Expr::Call { args, .. } if !args.is_empty()),
                "{src}"
            );
        }
        "FileNames" => assert!(result.value.to_string().contains("item.rum")),
        "StringCases" => assert_eq!(result.value, s.lower_text(r#"{"a","a"}"#).unwrap()),
        "StringReplace" => assert_eq!(result.value, Expr::string("zbz")),
        _ => {}
    }
}

fn withdrawn(s: &mut Session, spec: &BuiltinSpec, src: &str) {
    let name = spec.name;
    s.register_builtin(*spec);
    if spec.handler.is_none() {
        check_symbol(s, name);
    } else if matches!(name, "Public" | "PackageScope") {
        check_marker(s, name, src);
    } else {
        assert_eq!(
            s.eval_request(src).unwrap_err().error,
            SessionRequestError::Other {
                message: format!("suspension VM: unsupported handler or attributes for {name}"),
            }
        );
    }
}

#[test]
fn every_installed_route_is_exercised_with_real_grants_and_replacements() {
    let specs = unique(installed().registered_builtin_specs());
    let calls = include_str!("guests.rum").lines();
    let live = specs
        .values()
        .filter(|spec| spec.memory_growth == Growth::Incremental);
    assert_eq!(calls.clone().count(), 166);
    assert_eq!(live.clone().count(), 166);
    let mut guarded = vec![];
    for (spec, src) in live.zip(calls) {
        let name = spec.name;
        if spec.handler.is_some() {
            assert!(
                src.starts_with(&format!("System`{name}[")) && src.ends_with(']'),
                "{name}: {src}"
            );
        } else {
            assert_eq!(src, name);
        }
        let mut s = installed();
        if spec.capability != Capability::Pure {
            guarded.push(name);
            prepare(&mut s, name);
            s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
            let denied = s.eval_request(src).unwrap();
            assert_eq!(denied.value, Expr::system_symbol("$Failed"), "{src}");
            assert_eq!(denied.messages.len(), 1, "{src}");
            assert_eq!(denied.messages[0].tag, "sandbox", "{src}");
            s.set_capability_policy(CapabilityPolicy::unrestricted());
            s.set_file_io(Some(FileIoProvider::new(Files)));
        }
        canonical(&mut s, spec, src);
        // Even writing back the identical spec withdraws a canonical grant.
        withdrawn(&mut s, spec, src);
        s.register_builtin(BuiltinSpec::ordinary(
            name,
            "route probe",
            |_, _, _| Ok(Expr::small_integer(SENTINEL)),
            Growth::NonAmplifying,
        ));
        if spec.handler.is_some() {
            assert_eq!(
                s.eval_request(src).unwrap().value,
                Expr::small_integer(SENTINEL),
                "{src}"
            );
        } else {
            check_symbol(&mut s, name);
        }
        crate::install_core(&mut s);
        canonical(&mut s, spec, src);
    }
    assert_eq!(
        guarded,
        [
            "DumpSave",
            "EvaluationData",
            "FileNames",
            "RumProfileSnapshot",
            "Save",
            "TestReport"
        ]
    );
}
