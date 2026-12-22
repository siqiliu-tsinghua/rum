use super::super::source::workspace;
use super::{COMPOUND, OPERATIONS};

mod compiled;
mod grammar;
mod items;
mod mutations;
mod policy;
mod prepared;
mod sequence;
mod slots;
mod source;

type Rule = fn(&source::Unit) -> Result<(), String>;

const RULES: &[(&str, Rule)] = &[
    (sequence::CONTROL, sequence::entry),
    (sequence::CONTEXT, sequence::context),
    (sequence::STATE, sequence::owner),
    (prepared::FILE, prepared::entry),
    (prepared::FILE, prepared::drive),
    (prepared::FILE, prepared::receiver),
    (slots::REGISTRY, slots::codec),
    (slots::CHANNEL, slots::channel),
    (slots::WITNESS, slots::witness),
    (slots::ACTION, slots::action),
];

#[test]
fn all_waits_have_their_receivers_and_slots() {
    let mut project = source::Project::default();
    let mut errors = Vec::new();
    for &(file, check) in RULES {
        if let Err(reason) = check(project.get(file)) {
            errors.push(format!("{file} {reason}"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
