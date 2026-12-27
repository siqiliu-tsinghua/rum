//! Installer-owned values live with the target's registrations. Never copy
//! arbitrary definitions, dispatch metadata or a user's Default rules.
use super::{MemoryOwner, Session, Symbol};
use crate::runtime::{DownValue, Expr, TrustedSystemDownValueLhs};

pub(super) struct SystemValues {
    own: Vec<(Symbol, Expr)>,
    defaults: Vec<(Expr, Expr)>,
}

fn installed_own<const VERSION: u16>(session: &Session, owner: Symbol) -> Option<&Expr> {
    let definition = session.definitions.get(&owner)?;
    if !owner.is_system()
        || owner.identity().is_some()
        || !session.installed_system_own_values.contains(&owner)
        || definition.delayed_own_value.is_some()
        || definition.own_value_guards.is_some()
        || !definition.up_values.is_empty()
        || !definition.down_values.is_empty()
        || !definition.sub_values.is_empty()
    {
        return None;
    }
    definition.own_value.as_ref()
}

fn default_rows<const VERSION: u16>(stage: &Session, owner: Symbol) -> &[DownValue] {
    match stage.definitions.get(&owner) {
        Some(definition) => &definition.down_values,
        None => &[],
    }
}

fn matches_default<const VERSION: u16>(row: &DownValue, (lhs, rhs): &(Expr, Expr)) -> bool {
    !row.delayed && row.guards.is_empty() && &row.lhs == lhs && &row.rhs == rhs
}

// Check complete identities, including context and fresh id. Only the two
// closed catalog constructors can issue a proof for the trusted store.
fn trusted_default<const VERSION: u16>(
    lhs: &Expr,
) -> Result<TrustedSystemDownValueLhs, &'static str> {
    let invalid = "invalid installed default key";
    let Expr::Call { head, args } = lhs else {
        return Err(invalid);
    };
    if **head != Expr::system_symbol("Default") {
        return Err(invalid);
    }
    match args.as_ref() {
        [arg] if *arg == Expr::system_symbol("Plus") => {
            Ok(TrustedSystemDownValueLhs::default_for_plus())
        }
        [arg] if *arg == Expr::system_symbol("Times") => {
            Ok(TrustedSystemDownValueLhs::default_for_times())
        }
        _ => Err(invalid),
    }
}

impl SystemValues {
    pub(super) fn capture<const VERSION: u16>(source: &Session) -> Result<Self, &'static str> {
        let mut own = Vec::with_capacity(source.installed_system_own_values.len());
        for &owner in &source.installed_system_own_values {
            let value =
                installed_own::<VERSION>(source, owner).ok_or("invalid installed own value")?;
            own.push((owner, value.clone()));
        }

        // The trusted installer appends a marker on every call. The store
        // replaces an existing key in place, preserving its first position.
        let mut defaults: Vec<(Expr, Expr)> = Vec::new();
        for (&owner, markers) in &source.installed_system_down_values {
            if owner != Symbol::system("Default") || markers.is_empty() {
                return Err("invalid installed default owner");
            }
            'marker: for (lhs, rhs) in markers {
                for (key, value) in &mut defaults {
                    if key == lhs {
                        *value = rhs.clone();
                        continue 'marker;
                    }
                }
                trusted_default::<VERSION>(lhs)?;
                defaults.push((lhs.clone(), rhs.clone()));
            }
        }
        Ok(Self { own, defaults })
    }

    pub(super) fn apply<const VERSION: u16>(
        &self,
        stage: &mut Session,
    ) -> Result<(), &'static str> {
        for (owner, value) in &self.own {
            if installed_own::<VERSION>(stage, *owner) != Some(value) {
                stage.install_system_own_value(owner.name(), value.clone());
            }
        }
        let owner = Symbol::system("Default");
        for (i, expected) in self.defaults.iter().enumerate() {
            if let Some(row) = default_rows::<VERSION>(stage, owner).get(i) {
                if matches_default::<VERSION>(row, expected) {
                    continue;
                }
            }
            let (lhs, rhs) = expected;
            stage.install_system_down_value(trusted_default::<VERSION>(lhs)?, rhs.clone());
        }

        // Replacements append duplicate markers. Reconcile once, then
        // verify the actual store before the codec checks freshness and
        // seeds its budget. A split guard or reordered prefix is an error.
        if !self.defaults.is_empty()
            && stage.installed_system_down_values.get(&owner) != Some(&self.defaults)
        {
            stage
                .installed_system_down_values
                .insert(owner, self.defaults.clone());
            stage.refresh_memory_owner(MemoryOwner::InstalledSystemDownValues);
        }
        let rows = default_rows::<VERSION>(stage, owner);
        if stage.installed_system_down_values.len() != usize::from(!self.defaults.is_empty())
            || rows.len() != self.defaults.len()
        {
            return Err("installed default count mismatch");
        }
        for (row, expected) in rows.iter().zip(&self.defaults) {
            if !matches_default::<VERSION>(row, expected) {
                return Err("installed default prefix mismatch");
            }
        }
        for (owner, value) in &self.own {
            if installed_own::<VERSION>(stage, *owner) != Some(value) {
                return Err("installed own value mismatch");
            }
        }
        Ok(())
    }
}
