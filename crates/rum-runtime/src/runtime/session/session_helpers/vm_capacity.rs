//! The derived trace visits the expression and symbol occurrences in a
//! rollback checkpoint. Its owned buffers survive a guest segment too.
use super::*;
use crate::runtime::debug_tools::resources::vm_payload_bytes;
use crate::runtime::model::OutputStamp;
use crate::runtime::options::SymbolOptionEntry;
use crate::runtime::vm::scope::{visit_selectors, visit_vec};

fn output<T>(v: &mut dyn FrameRootVisitor, log: &OutputLog<T>) {
    v.visit_vm_capacity(log.capacity(), size_of::<(OutputStamp, T)>());
}

fn messages<'a>(v: &mut dyn FrameRootVisitor, items: impl IntoIterator<Item = &'a RuntimeMessage>) {
    for m in items {
        v.visit_vm_capacity(m.symbol.capacity(), 1);
        v.visit_vm_capacity(m.tag.capacity(), 1);
        v.visit_vm_capacity(m.text.capacity(), 1);
    }
}

fn strings(v: &mut dyn FrameRootVisitor, items: &Vec<String>) {
    visit_vec(v, items);
    for item in items {
        v.visit_vm_capacity(item.capacity(), 1);
    }
}

/// Only the owned tag text is missing from a rooted map. Symbols and
/// immediate/delayed values already go through the derived root trace.
#[derive(Default)]
pub(in crate::runtime) struct LoaderTags(usize);

impl FrameRootTrace for LoaderTags {
    fn trace_roots(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.0, 1);
    }
}

impl LoaderSnapshot {
    pub(in crate::runtime) fn message_tags(&self) -> LoaderTags {
        LoaderTags(
            self.message_definitions
                .keys()
                .fold(0usize, |bytes, key| bytes.saturating_add(key.tag.len())),
        )
    }

    /// Rust locals have no frame trace during the guest callback. Include
    /// the key's bare symbol here as well, until handoff to a rooted owner.
    pub(in crate::runtime) fn native_key_bytes(&self) -> usize {
        vm_payload_bytes(|v| {
            for key in self.message_definitions.keys() {
                v.visit_symbol(&key.symbol);
                v.visit_vm_capacity(key.tag.len(), 1);
            }
        })
    }

    pub(in crate::runtime) fn visit_vm_capacity(
        &self,
        v: &mut dyn FrameRootVisitor,
        guarded: bool,
    ) {
        if !guarded {
            self.message_tags().trace_roots(v);
        }
        strings(v, &self.context_path);
        strings(v, &self.loaded_packages);
        visit_vec(v, &self.context_stack);
        for frame in &self.context_stack {
            strings(v, &frame.previous_context_path);
            v.visit_vm_capacity(frame.previous_context.capacity(), 1);
            v.visit_vm_capacity(frame.opened_context.capacity(), 1);
        }
        v.visit_vm_capacity(self.current_context.capacity(), 1);
        visit_vec(v, &self.package_search_paths);
        for path in &self.package_search_paths {
            v.visit_vm_capacity(path.capacity(), 1);
        }
        for options in self.options.values() {
            v.visit_vm_capacity(options.capacity(), size_of::<SymbolOptionEntry>());
        }
        for definition in self.definitions.values() {
            visit_vec(v, &definition.up_values);
            visit_vec(v, &definition.down_values);
            visit_vec(v, &definition.sub_values);
        }
        for values in self.installed_system_down_values.values() {
            visit_vec(v, values);
        }
        visit_vec(v, &self.sealed_units);
        for unit in &self.sealed_units {
            v.visit_vm_capacity(unit.package_context.capacity(), 1);
            visit_vec(v, &unit.public);
            visit_vec(v, &unit.package_scope);
        }
        visit_selectors(
            v,
            &self.disabled_message_selectors,
            self.disabled_message_selectors.capacity(),
        );
        output(v, &self.messages);
        messages(v, self.messages.iter());
        visit_vec(v, &self.last_message_list);
        messages(v, &self.last_message_list);
        output(v, &self.trace_events);
        for (event, _) in self.trace_events.iter() {
            if let TraceEvent::DefinitionStored { symbol, .. } = event {
                v.visit_vm_capacity(symbol.capacity(), 1);
            }
        }
    }
}

impl EvaluationRollbackSnapshot {
    pub(in crate::runtime) fn loader(&self) -> &LoaderSnapshot {
        &self.loader
    }

    pub(in crate::runtime) fn visit_vm_capacity(
        &self,
        v: &mut dyn FrameRootVisitor,
        guarded: bool,
    ) {
        self.loader.visit_vm_capacity(v, guarded);
        visit_vec(v, &self.evaluation_stack);
        visit_vec(v, &self.load_stack);
        for path in &self.load_stack {
            v.visit_vm_capacity(path.capacity(), 1);
        }
        visit_vec(v, &self.option_value_scopes);
        for scope in &self.option_value_scopes {
            v.visit_vm_capacity(scope.explicit().capacity(), size_of::<SymbolOptionEntry>());
        }
        visit_vec(v, &self.module_activations);
        for module in &self.module_activations {
            visit_vec(v, &module.gensyms);
        }
        visit_vec(v, &self.monitor_scopes);
        for scope in &self.monitor_scopes {
            if let Some(last) = &scope.last_display {
                v.visit_vm_capacity(last.capacity(), 1);
            }
        }
        visit_vec(v, &self.reap_scopes);
        for scope in &self.reap_scopes {
            visit_vec(v, &scope.patterns);
            visit_vec(v, &scope.buckets_by_pattern);
            for group in &scope.buckets_by_pattern {
                visit_vec(v, &group.buckets);
                for bucket in &group.buckets {
                    visit_vec(v, &bucket.values);
                }
            }
        }
        v.visit_vm_capacity(self.queued_input_responses.capacity(), size_of::<String>());
        for input in &self.queued_input_responses {
            v.visit_vm_capacity(input.capacity(), 1);
        }
        output(v, &self.prints);
        for line in self.prints.iter() {
            v.visit_vm_capacity(line.capacity(), 1);
        }
        output(v, &self.handled_non_loader_eval_errors);
        messages(v, self.handled_non_loader_eval_errors.iter());
        if let Some(request) = &self.pending_input_request {
            v.visit_vm_capacity(request.prompt.capacity(), 1);
        }
        if let Some(request) = &self.pending_request {
            if let Some(order) = request.order() {
                v.visit_vm_capacity(1, size_of::<PendingReport>());
                visit_vec(v, &order.committed);
                v.visit_vm_capacity(order.prints.capacity(), size_of::<Deferred>());
                v.visit_vm_capacity(order.messages.capacity(), size_of::<Deferred>());
            }
            let reported = &request.report().reported;
            visit_vec(v, &reported.messages);
            messages(v, &reported.messages);
            strings(v, &reported.prints);
            visit_vec(v, &reported.trace);
        }
    }
}
