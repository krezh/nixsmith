use std::collections::{BTreeSet, HashMap};

use nixsmith_core::{StepDerivation, StorePath};

/// Which derivations can be built now.
pub struct Queue {
    waiting_for: HashMap<StorePath, BTreeSet<StorePath>>,
    needed_by: HashMap<StorePath, Vec<StorePath>>,
    ready: Vec<StorePath>,
}

impl Queue {
    pub fn new(derivations: &[StepDerivation]) -> Self {
        let mut queue = Self {
            waiting_for: HashMap::new(),
            needed_by: HashMap::new(),
            ready: Vec::new(),
        };
        for step in derivations.iter().rev() {
            for input in &step.after {
                let needed_by = queue.needed_by.entry(input.clone()).or_default();
                needed_by.push(step.derivation.clone());
            }
            if step.after.is_empty() {
                queue.ready.push(step.derivation.clone());
            } else {
                let after = step.after.iter().cloned().collect();
                queue.waiting_for.insert(step.derivation.clone(), after);
            }
        }
        queue
    }

    pub fn next(&mut self) -> Option<StorePath> {
        self.ready.pop()
    }

    /// What needs a derivation that failed never becomes ready, so this is only for others.
    pub fn succeeded(&mut self, derivation: &StorePath) {
        for next in self.needed_by.remove(derivation).unwrap_or_default() {
            if let Some(waiting_for) = self.waiting_for.get_mut(&next) {
                waiting_for.remove(derivation);
                if waiting_for.is_empty() {
                    self.waiting_for.remove(&next);
                    self.ready.push(next);
                }
            }
        }
    }
}
