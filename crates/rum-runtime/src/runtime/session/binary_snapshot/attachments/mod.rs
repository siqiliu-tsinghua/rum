//! Section 5, little endian, strictly increasing by owner symbol index.
//! One nonempty row per attached owner, in this order
//!
//! - u32 owner, u16 normalized attribute mask (Attribute::bit). All 16
//!   bits are assigned. Of HoldAll, HoldFirst and HoldRest at most one
//!   may be set. HoldAllComplete is independent.
//! - u32 option count, then (u32 name index, bool delayed, prefix value)
//!   in storage order. Lookup by short name makes this order significant.
//! - bool syntax present, then one prefix value if present
//! - u32 template count, then (text tag, bool immediate, bool delayed,
//!   present values in that order) in strictly increasing UTF-8 tag order.
//!
//! Booleans are one byte, 0 or 1. Text is a u32 byte length and UTF-8.
//! Values are opaque and use the section 4 prefix grammar. MessageName
//! accepts arbitrary string tags. A dual template has a single key and
//! counts once. Nested counts are bounded by the image and value budgets.

use super::{
    Budget, Index, Phase, Result, SYSTEM_CONTEXT, Session, Symbol,
    values::{Decoder, Node},
    wire::Section,
};
use crate::runtime::{AttributeSet, metadata::ALL_ATTRIBUTES};

mod capture;
mod install;
pub(super) use capture::capture;

#[inline]
fn mask(attributes: AttributeSet) -> u16 {
    attributes.iter().fold(0, |bits, attr| bits | attr.bit())
}

#[inline]
fn attributes(bits: u16) -> Result<AttributeSet> {
    let mut set = AttributeSet::empty();
    for attr in ALL_ATTRIBUTES {
        if bits & attr.bit() != 0 {
            set.insert(attr);
        }
    }
    // Projection drops unknown bits and normalizes the three hold bits.
    if mask(set) != bits {
        return Err("invalid attribute mask");
    }
    Ok(set)
}

struct Template<'a> {
    tag: &'a str,
    immediate: bool,
    delayed: bool,
}

struct Record<'a> {
    owner: usize,
    attributes: AttributeSet,
    options: Vec<(usize, bool)>,
    syntax: bool,
    messages: Vec<Template<'a>>,
    tokens: Vec<Node<'a>>,
}

pub(super) struct Attached<'a>(Vec<Record<'a>>);

impl<'a> Attached<'a> {
    #[inline]
    pub(super) fn contains(&self, i: usize) -> bool {
        self.0.binary_search_by_key(&i, |r| r.owner).is_ok()
    }

    #[inline]
    pub(super) fn links(
        &self,
    ) -> impl Iterator<Item = (usize, impl Iterator<Item = Node<'a>> + '_)> {
        self.0.iter().map(|r| {
            let names = r.options.iter().map(|&(i, _)| Node::Symbol(i));
            (r.owner, names.chain(r.tokens.iter().copied()))
        })
    }

    pub(super) fn read<const VERSION: u16>(
        Section { count, mut data }: Section<'a, VERSION>,
        decoder: &mut Decoder,
        index: &Index<'a>,
        used: &mut [bool],
        protected: &[bool],
        budget: &Budget<VERSION>,
    ) -> Result<Self> {
        // Fixed fields alone take 15 bytes. Don't reserve for a bogus count.
        if count > data.rest().len() / 15 {
            return Err("truncated image");
        }
        let mut records = budget.vec(count)?;
        let mut last = None;
        // Stamp by owner so a large option list needs no per-key search
        // and a succession of short lists never clears a symbol-sized map.
        let mut seen = Vec::new();
        for _ in 0..count {
            budget.poll(Phase::Attached)?;
            let owner = data.index()?;
            if index.get(owner)?.0 == SYSTEM_CONTEXT {
                return Err("System metadata override");
            }
            if protected[owner] {
                return Err("protected metadata override");
            }
            if last.is_some_and(|prev| prev >= owner) {
                return Err("unsorted or duplicate metadata owner");
            }
            last = Some(owner);
            let attributes = attributes(data.mask()?)?;
            let mut tokens = Vec::new();
            let n = data.index()?;
            if n > used.len() || n > data.rest().len() / 10 {
                return Err("invalid option count");
            }
            if n != 0 && seen.is_empty() {
                seen = budget.vec(used.len())?;
                seen.resize(used.len(), usize::MAX);
            }
            let mut options = budget.vec(n)?;
            for _ in 0..n {
                budget.poll(Phase::Attached)?;
                let name = data.index()?;
                *used.get_mut(name).ok_or("invalid option name link")? = true;
                if seen[name] == owner {
                    return Err("duplicate option name");
                }
                seen[name] = owner;
                options.push((name, data.boolean()?));
                decoder.read(&mut data, &mut tokens, used, budget)?;
            }
            let syntax = data.boolean()?;
            if syntax {
                decoder.read(&mut data, &mut tokens, used, budget)?;
            }
            let n = data.index()?;
            if n > data.rest().len() / 11 {
                return Err("invalid message count");
            }
            let mut messages = budget.vec(n)?;
            let mut previous = None;
            for _ in 0..n {
                budget.poll(Phase::Attached)?;
                let tag = data.text()?;
                if previous.is_some_and(|prev| prev >= tag) {
                    return Err("unsorted or duplicate message tag");
                }
                previous = Some(tag);
                let immediate = data.boolean()?;
                let delayed = data.boolean()?;
                if !immediate && !delayed {
                    return Err("missing message template");
                }
                for present in [immediate, delayed] {
                    if present {
                        decoder.read(&mut data, &mut tokens, used, budget)?;
                    }
                }
                messages.push(Template {
                    tag,
                    immediate,
                    delayed,
                });
            }
            if attributes.is_empty() && tokens.is_empty() {
                return Err("empty metadata record");
            }
            // An owner cannot make itself reachable. Membership is checked
            // against sections 2–4 by the same pass that checks seal links.
            records.push(Record {
                owner,
                attributes,
                options,
                syntax,
                messages,
                tokens,
            });
        }
        data.finish()?;
        budget.discard(seen)?;
        Ok(Self(records))
    }
}

#[cfg(test)]
mod tests;
