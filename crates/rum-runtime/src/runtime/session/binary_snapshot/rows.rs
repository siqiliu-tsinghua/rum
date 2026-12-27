//! Rows are grouped by (owner, kind). Within a group, position is the
//! evaluator's dispatch precedence, including ties and Default's append order.

use super::budget::{Budget, Deadline, Phase};
use super::symbols::{Index, Key, key};
use super::values::{self, Decoder, Node, Nodes};
use super::wire::{MAX_ROWS, Section, Writer};
use super::{Expr, Result, SYSTEM_CONTEXT, Symbol};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Hash, Eq, PartialEq, Ord, PartialOrd)]
#[repr(u8)]
pub(super) enum Kind {
    Own = 0,
    Up = 1,
    Down = 2,
    Sub = 3,
}

impl Kind {
    #[inline]
    fn read(tag: u8) -> Result<Self> {
        match tag {
            0 => Ok(Self::Own),
            1 => Ok(Self::Up),
            2 => Ok(Self::Down),
            3 => Ok(Self::Sub),
            _ => Err("invalid definition kind"),
        }
    }
}

pub(super) struct Row<'a> {
    pub(super) owner: &'a Symbol,
    pub(super) kind: Kind,
    pub(super) delayed: bool,
    pub(super) lhs: Option<&'a Expr>,
    pub(super) rhs: &'a Expr,
    pub(super) guards: &'a [Expr],
}

impl<'a> Row<'a> {
    pub(super) fn collect<const VERSION: u16>(
        &self,
        nodes: &mut Nodes,
        keys: &mut BTreeSet<Key<'a>>,
        deadline: &Deadline<VERSION>,
    ) -> Result<()> {
        keys.insert(key(self.owner));
        if let Some(lhs) = self.lhs {
            nodes.collect(lhs, keys, deadline)?;
        }
        nodes.collect(self.rhs, keys, deadline)?;
        for guard in self.guards {
            nodes.collect(guard, keys, deadline)?;
        }
        Ok(())
    }

    pub(super) fn write<const VERSION: u16>(
        &self,
        index: &Index<'_>,
        out: &mut Writer<'_, VERSION>,
    ) -> Result<()> {
        out.index(index.index(key(self.owner))?)?;
        out.byte(self.kind as u8)?;
        out.byte(u8::from(self.delayed))?;
        if let Some(lhs) = self.lhs {
            values::write(lhs, index, out)?;
        }
        values::write(self.rhs, index, out)?;
        out.index(self.guards.len())?;
        for guard in self.guards {
            values::write(guard, index, out)?;
        }
        Ok(())
    }
}

pub(super) struct Pending<'a> {
    pub(super) owner: usize,
    pub(super) kind: Kind,
    pub(super) delayed: bool,
    pub(super) tokens: Vec<Node<'a>>,
    pub(super) guards: usize,
}

pub(super) fn read<'a, const VERSION: u16>(
    Section { count, mut data }: Section<'a, VERSION>,
    decoder: &mut Decoder,
    index: &Index<'_>,
    used: &mut [bool],
    owners: &mut [bool],
    budget: &Budget<VERSION>,
) -> Result<Vec<Pending<'a>>> {
    let mut previous = None;
    let mut rows = budget.vec(count)?;
    for _ in 0..count {
        budget.poll(Phase::Value)?;
        let owner = data.index()?;
        let (context, name, _) = index.get(owner)?;
        let kind = Kind::read(data.byte()?)?;
        if context == SYSTEM_CONTEXT && (name != "Default" || kind != Kind::Down) {
            return Err("invalid System owner");
        }
        if let Some(last) = previous {
            if (owner, kind) < last || (kind == Kind::Own && (owner, kind) == last) {
                return Err("unsorted definition or duplicate own value");
            }
        }
        previous = Some((owner, kind));
        used[owner] = true;
        let delayed = data.boolean()?;
        owners[owner] = true;
        let mut tokens = Vec::new();
        if kind != Kind::Own {
            decoder.read(&mut data, &mut tokens, used, budget)?;
        }
        decoder.read(&mut data, &mut tokens, used, budget)?;
        let guards = data.index()?;
        // The shortest possible value is a one-byte tag and a u32.
        if guards > data.rest().len() / 5 {
            return Err("truncated image");
        }
        for _ in 0..guards {
            decoder.read(&mut data, &mut tokens, used, budget)?;
        }
        rows.push(Pending {
            owner,
            kind,
            delayed,
            tokens,
            guards,
        });
    }
    data.finish()?;
    Ok(rows)
}

pub(super) fn write<const VERSION: u16>(
    rows: &[Row<'_>],
    index: &Index<'_>,
    out: &mut Writer<'_, VERSION>,
) -> Result<()> {
    if rows.len() > MAX_ROWS {
        return Err("too many definition rows");
    }
    out.section(rows.len(), |out| {
        for row in rows {
            row.write(index, out)?;
        }
        Ok(())
    })
}
