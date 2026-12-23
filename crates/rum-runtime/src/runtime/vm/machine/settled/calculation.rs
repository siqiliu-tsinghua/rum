//! Transport through numeric folding. Track positional permutations on
//! both sides of a fold. The numeric term may move, disappear, or reduce
//! several inputs to a single coefficient. No input is looked up by value
//! in the answer.
use super::*;
use crate::runtime::{
    Attribute, EvalError, compare_expr_canonical, expr_as_non_negative_usize,
    is_system_symbol_name, list_items, vm::profile,
};
use rum_core::{Atom, Symbol};

fn number(v: &Expr) -> bool {
    matches!(v, Expr::Atom(Atom::Integer(_) | Atom::Rational(_)))
}

fn parts<'a>(v: &'a Expr, name: &str) -> Option<&'a [Expr]> {
    match v {
        Expr::Call { head, args } if is_system_symbol_name(head, name) => Some(args),
        _ => None,
    }
}

struct Plan {
    // Per normalized argument, the rank among symbolic operands.
    rank: Vec<usize>,
    count: usize,
    lists: Vec<Option<usize>>,
    direct: bool,
    leading_coefficient: Option<bool>,
    slot: usize,
}

fn grouping(sum: bool) -> (&'static str, usize) {
    if sum { ("Times", 1) } else { ("Power", 0) }
}

impl Plan {
    fn new(
        state: &mut Option<Box<State>>,
        s: &Session,
        name: Symbol,
        slot: usize,
        args: &[Expr],
    ) -> Option<Self> {
        let records = marks(state)?;
        let live = |m: &Mark| matches!(m.place,Place::Operand(i) if i>=slot);
        if !records.iter().any(live) {
            return None;
        }
        let attrs = s.attribute_set_for_symbol(&name);
        let head = Expr::Atom(Atom::Symbol(name));
        let items = normalize::elements(
            slot,
            &head,
            args,
            !attrs.sequence_hold(),
            attrs.contains(Attribute::Flat),
            attrs.contains(Attribute::Orderless),
        );
        records.retain_mut(|m| {
            if !live(m) {
                return true;
            }
            for (i, item) in items.iter().enumerate() {
                if let Some(length) = item.position(m) {
                    m.place = Place::Operand(slot);
                    m.path.truncate(length);
                    m.path.push(i);
                    return true;
                }
            }
            false
        });
        let mut rank = Vec::new();
        let mut lists = Vec::new();
        let mut count = 0;
        let mut direct = true;
        let mut leading_coefficient = None;
        let (group, _) = grouping(name.name() == "Plus");
        for item in items {
            rank.push(count);
            if count == 0 && !number(item.value) {
                leading_coefficient = match parts(item.value, "Times") {
                    None => Some(false),
                    Some([coefficient, _]) if number(coefficient) => Some(true),
                    _ => None,
                };
            }
            count += usize::from(!number(item.value));
            direct &= parts(item.value, group).is_none();
            lists.push(list_items(item.value).map(<[Expr]>::len));
        }
        Some(Self {
            rank,
            count,
            lists,
            direct,
            leading_coefficient,
            slot,
        })
    }

    /// Threading broadcasts a scalar to each row, but transfers a list
    /// argument's i-th child only to the i-th call.
    fn threaded(&self, records: &mut Vec<Mark>) {
        let Some(width) = self.lists.iter().flatten().next().copied() else {
            return;
        };
        for i in 0..records.len() {
            if records[i].place != Place::Operand(self.slot) {
                continue;
            }
            let Some(arg) = records[i].path.pop() else {
                continue;
            };
            if self.lists.get(arg).is_some_and(Option::is_some) {
                if let Some(row) = records[i].path.pop() {
                    records[i].path.extend([arg, row]);
                }
            } else {
                records[i].path.push(arg);
                for row in 1..width {
                    let mut copy = records[i].clone();
                    copy.path.push(row);
                    records.push(copy);
                }
                records[i].path.push(0);
            }
        }
    }

    fn returned(&self, records: &mut Vec<Mark>, name: Symbol, value: &Expr) {
        if name.name() == "Power" || self.lists.iter().any(Option::is_some) {
            if parts(value, name.name()).is_none() {
                records.retain(|m| m.place != Place::Operand(self.slot));
            }
            return;
        }
        let children = parts(value, name.name());
        let result = children.unwrap_or_else(|| std::slice::from_ref(value));
        let mut terms = result
            .iter()
            .enumerate()
            .filter(|(_, item)| !number(item))
            .map(|(i, term)| (i, term, 1))
            .collect::<Vec<_>>();
        let grouped = terms.len() < self.count;
        let (group, base) = grouping(name.name() == "Plus");
        // Two canonical nonzero summands that combined to one term
        // have the first summand's kernel. Remove its old coefficient
        // before applying the possibly different output multiplier.
        if grouped && !self.direct && name.name() == "Plus" && self.count == 2 && terms.len() == 1 {
            let (position, term, _) = terms[0];
            let coefficient = matches!(parts(term,"Times"),Some([n,_]) if number(n));
            records.retain_mut(|m| {
                if m.place != Place::Operand(self.slot) {
                    return true;
                }
                let Some(weighted) = self.leading_coefficient else {
                    return false;
                };
                if m.path.pop().and_then(|arg| self.rank.get(arg)) != Some(&0)
                    || weighted && m.path.pop() != Some(1)
                {
                    return false;
                }
                if coefficient {
                    m.path.push(1)
                }
                if children.is_some() {
                    m.path.push(position)
                }
                true
            });
            return;
        }
        if grouped && self.direct {
            // A group formed solely from unit terms has cardinality
            // equal to its new coefficient or exponent. Undo the
            // wrapper's permutation, retaining the first input rank
            // in each group, as canonical arithmetic does.
            for (_, term, n) in &mut terms {
                if let Some(pair) = parts(term, group).filter(|v| v.len() == 2) {
                    *n = expr_as_non_negative_usize(&pair[1 - base]).unwrap_or(0);
                    *term = &pair[base];
                }
            }
            terms.sort_by(|a, b| compare_expr_canonical(a.1, b.1));
        }
        let mut total = 0usize;
        let mut positions = Vec::new();
        for (i, _, width) in terms {
            positions.push((total, i, width > 1));
            total = total.saturating_add(width);
        }
        records.retain_mut(|m| {
            if m.place != Place::Operand(self.slot) {
                return true;
            }
            if total != self.count {
                return false;
            }
            let Some(rank) = m.path.pop().and_then(|arg| self.rank.get(arg)) else {
                return false;
            };
            let Ok(pos) = positions.binary_search_by_key(rank, |entry| entry.0) else {
                return false;
            };
            let (_, index, wrapped) = positions[pos];
            if wrapped {
                m.path.push(base)
            }
            if children.is_some() {
                m.path.push(index)
            }
            true
        });
    }
}

impl Machine {
    pub(in crate::runtime::vm::machine) fn calculation(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: Vec<Expr>,
        profile: &mut profile::Active,
    ) -> Result<(), EvalError> {
        let depth = self.frames.len();
        let plan = Plan::new(&mut self.state, s, name, self.values.len(), &args);
        self.eager_primitive(s, name, args, profile)?;
        let Some(plan) = plan else { return Ok(()) };
        if self.frames.len() == depth {
            if let (Some(records), Some(answer)) =
                (marks(&mut self.state), self.values.get(plan.slot))
            {
                plan.returned(records, name, answer);
            }
        } else if matches!(self.frames.last(), Some(Frame::Reconstruct(_))) {
            to_scan(&mut self.state, depth + 1, plan.slot);
        } else if let Some(records) = marks(&mut self.state) {
            plan.threaded(records);
            self.settle_operands();
        }
        Ok(())
    }
}
