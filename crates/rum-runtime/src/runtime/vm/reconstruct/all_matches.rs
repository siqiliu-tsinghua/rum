//! ReplaceList exhausts the matcher before running the first replacement.
use super::keys::Keys;
use super::matching::Test;
use super::*;

#[derive(Default, FrameRootTrace)]
pub(super) struct Collection {
    choices: Vec<Choice>,
    pub(super) answers: Vec<SymbolExprMap>,
}

#[derive(FrameRootTrace)]
struct Choice {
    bindings: SymbolExprMap,
    branches: Saved,
    suffix: Vec<Test>,
}

#[derive(FrameRootTrace)]
enum Saved {
    Branches(Branches),
    Keys(Box<Keys>, usize),
}

impl Reconstruction {
    pub(super) fn save_choices(&mut self, branches: Branches, bindings: SymbolExprMap) {
        if let Some(collection) = &mut self.collection {
            collection.save(Saved::Branches(branches), bindings, &self.work);
        } else {
            self.argument(super::arguments::Argument::Retry(branches, bindings));
        }
    }

    pub(super) fn finish_match(&mut self, values: &mut Vec<Expr>) {
        if let Some(collection) = &mut self.collection {
            if self.matched {
                collection.answers.push(std::mem::take(&mut self.bindings));
            }
            if let Some(choice) = collection.choices.pop() {
                self.work.push(Work::Boolean);
                self.work
                    .extend(choice.suffix.into_iter().rev().map(Work::Match));
                match choice.branches {
                    Saved::Branches(branches) => self.try_choice(branches, choice.bindings),
                    Saved::Keys(keys, next) => {
                        self.matched = true;
                        self.bindings = choice.bindings;
                        self.key_candidate(*keys, next);
                    }
                }
                return;
            }
            self.matched = !collection.answers.is_empty();
        }
        values.push(boolean(self.matched));
    }
}

impl Collection {
    pub(super) fn save_key_choice(
        &mut self,
        keys: Keys,
        next: usize,
        bindings: SymbolExprMap,
        work: &[Work],
    ) {
        self.save(Saved::Keys(Box::new(keys), next), bindings, work);
    }

    fn save(&mut self, branches: Saved, bindings: SymbolExprMap, work: &[Work]) {
        let suffix = work
            .iter()
            .rev()
            .map_while(|w| match w {
                Work::Match(test) => Some(test.clone()),
                _ => None,
            })
            .collect();
        self.choices.push(Choice {
            branches,
            bindings,
            suffix,
        });
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.choices.capacity(), size_of::<Choice>());
        v.visit_vm_capacity(self.answers.capacity(), size_of::<SymbolExprMap>());
        for bindings in &self.answers {
            v.visit_vm_capacity(bindings.capacity(), size_of::<(Symbol, Expr)>());
        }
        for choice in &self.choices {
            v.visit_vm_capacity(choice.bindings.capacity(), size_of::<(Symbol, Expr)>());
            match &choice.branches {
                Saved::Branches(branches) => branches.visit_capacity(v),
                Saved::Keys(keys, _) => {
                    v.visit_vm_capacity(1, size_of::<Keys>());
                    keys.visit_capacity(v);
                }
            }
            super::choices::visit_tests(&choice.suffix, v);
        }
    }
}
