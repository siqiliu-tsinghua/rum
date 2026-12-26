//! Rows are grouped by (owner, kind). Within a group, position is the
//! evaluator's dispatch precedence, including ties and Default's append order.

use super::symbols::{Index, Key, key};
use super::values::{self, Nodes, Value};
use super::wire::{MAX_ROWS, Section, Writer};
use super::{Expr, Result, SYSTEM_CONTEXT, Symbol};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
#[repr(u8)]
pub(super) enum Kind {
    Own = 0,
    Up = 1,
    Down = 2,
    Sub = 3,
}

impl Kind {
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
    pub(super) fn collect(&self, nodes: &mut Nodes, keys: &mut BTreeSet<Key<'a>>) -> Result<()> {
        keys.insert(key(self.owner));
        if let Some(lhs) = self.lhs {
            nodes.collect(lhs, keys)?;
        }
        nodes.collect(self.rhs, keys)?;
        for guard in self.guards {
            nodes.collect(guard, keys)?;
        }
        Ok(())
    }

    pub(super) fn write(&self, index: &Index<'_>, out: &mut Writer) -> Result<()> {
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
    pub(super) lhs: Option<Value<'a>>,
    pub(super) rhs: Value<'a>,
    pub(super) guards: Vec<Value<'a>>,
}

pub(super) fn read<'a>(
    Section { count, mut data }: Section<'a>,
    index: &Index<'_>,
    used: &mut [bool],
) -> Result<Vec<Pending<'a>>> {
    let mut nodes = Nodes::default();
    let mut previous = None;
    let mut rows = Vec::new();
    for _ in 0..count {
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
        let lhs = (kind != Kind::Own)
            .then(|| Value::read(&mut data, &mut nodes, used))
            .transpose()?;
        if lhs
            .as_ref()
            .is_some_and(|lhs| !lhs.possible_rule_for(owner))
        {
            return Err("frozen lhs does not match definition owner or kind");
        }
        let rhs = Value::read(&mut data, &mut nodes, used)?;
        let count = data.index()?;
        // Never allocate from an untrusted count. Each guard consumes nodes.
        let mut guards = Vec::new();
        for _ in 0..count {
            guards.push(Value::read(&mut data, &mut nodes, used)?);
        }
        rows.push(Pending {
            owner,
            kind,
            delayed,
            lhs,
            rhs,
            guards,
        });
    }
    data.finish()?;
    Ok(rows)
}

pub(super) fn write(rows: &[Row<'_>], index: &Index<'_>, out: &mut Writer) -> Result<()> {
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
