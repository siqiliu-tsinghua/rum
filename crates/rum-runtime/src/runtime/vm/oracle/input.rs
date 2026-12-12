//! Select only the actual suspended child, then its active wrappers, stopping
//! at the real discard boundary. Tokens contain no borrowed machine state.
use super::*;
use crate::runtime::vm::{frames::Frame, machine::Machine};

impl Machine {
    #[cfg(test)]
    pub(in crate::runtime::vm) fn direct_input_listener(&self, s: &Session) -> Option<Key> {
        use crate::runtime::vm::{bytecode::Instruction as I, guest::Op};
        let Mode::Vm(debug) = &s.engine.mode else {
            return None;
        };
        if debug.observers.is_empty() {
            return None;
        }
        let Frame::Code(code) = self.frames.last()? else {
            return None;
        };
        let block = &self.program.blocks[code.block];
        block.check_issue(s, code.last_pc).ok()?;
        let name = match block.get(code.last_pc)? {
            I::InputString(_) => Symbol::system("InputString"),
            I::Guest(Op::Input(_)) => Symbol::system("Input"),
            I::Guest(Op::DispatchPrepared(name, ..)) if s.vm_is_witness(*name) => *name,
            _ => return None,
        };
        s.vm_event_key(name)
    }
    pub(in crate::runtime::vm) fn input_listeners(&self, _s: &Session, first: usize) -> Vec<Key> {
        let mut keys = Vec::new();
        #[cfg(test)]
        keys.extend(self.direct_input_listener(_s));
        for frame in self.frames[first..].iter().rev() {
            if let Frame::Scope(scope) = frame {
                if let Phase::ObserveInput(wait) = scope.phase {
                    keys.push(wait.witness);
                    #[cfg(test)]
                    keys.extend(wait.listener);
                }
            }
        }
        keys
    }
}
