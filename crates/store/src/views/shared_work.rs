//! What several outputs need, and which of them wait for it.

use std::collections::{BTreeSet, HashMap};

use nixsmith_core::views::{SharedDerivation, WaitsFor, WorkState};

use super::build_work::{BuildWork, Derivation};
use super::decode::decode;

/// Of those that wait, were built or were not built, only this many are shown.
const MOST: usize = 100;
/// How many names an output gives of what it waits for.
const NAMES: usize = 3;

/// Without those that are an output, which are shown as one.
pub struct SharedWork<'a> {
    /// In the order in which they are shown.
    derivations: Vec<(&'a Derivation, WorkState)>,
    /// All steps that each output needs, in the order of the outputs.
    needs: Vec<BTreeSet<i64>>,
}

impl<'a> SharedWork<'a> {
    pub fn new(work: &'a BuildWork) -> Result<Self, sqlx::Error> {
        let own: BTreeSet<Option<i64>> = work.outputs.iter().map(|o| o.derivation_id).collect();
        let mut derivations = Vec::new();
        for derivation in work.shared().filter(|d| !own.contains(&Some(d.id))) {
            derivations.push((derivation, decode(&derivation.state)?));
        }
        let order = Order::new(work)?;
        derivations.sort_by_key(|(derivation, state)| order.place(derivation, *state));
        let steps: HashMap<i64, i64> = work.derivations.iter().map(|d| (d.id, d.step_id)).collect();
        let needs = work.outputs.iter().map(|output| {
            let own = output.derivation_id.and_then(|id| steps.get(&id));
            own.map(|own| work.all_steps(*own)).unwrap_or_default()
        });
        Ok(Self {
            needs: needs.collect(),
            derivations,
        })
    }

    pub fn derivations(&self) -> Vec<&'a Derivation> {
        self.derivations.iter().map(|(found, _)| *found).collect()
    }

    /// Everything that is being built or has failed, and some of the others.
    pub fn details(&self, work: &BuildWork) -> Result<Vec<SharedDerivation>, sqlx::Error> {
        let mut counts: HashMap<u8, usize> = HashMap::new();
        let mut shown = Vec::new();
        for (derivation, state) in &self.derivations {
            let count = counts.entry(group(*state)).or_default();
            *count += 1;
            let is_always = matches!(state, WorkState::Building | WorkState::Failed);
            if !is_always && *count > MOST {
                continue;
            }
            let needed_by = (0..).zip(&self.needs);
            let needed_by = needed_by.filter(|(_, steps)| steps.contains(&derivation.step_id));
            shown.push(SharedDerivation {
                details: work.derivation(derivation)?,
                needed_by: needed_by.map(|(output, _)| output).collect(),
            });
        }
        Ok(shown)
    }

    /// What the output at this place still needs.
    pub fn waits_for(&self, output: usize) -> WaitsFor {
        let steps = &self.needs[output];
        let missing = self.derivations.iter().filter(|(derivation, state)| {
            matches!(state, WorkState::Building | WorkState::Waiting)
                && steps.contains(&derivation.step_id)
        });
        WaitsFor {
            first: missing
                .clone()
                .take(NAMES)
                .map(|(derivation, _)| derivation.path.clone())
                .collect(),
            total: missing.count() as u64,
        }
    }
}

fn group(state: WorkState) -> u8 {
    match state {
        WorkState::Failed => 0,
        WorkState::Building => 1,
        WorkState::Waiting => 2,
        WorkState::DependencyFailed | WorkState::Cancelled | WorkState::Skipped => 3,
        WorkState::Succeeded => 4,
    }
}

/// What is likely to be built next comes first.
struct Order {
    /// Steps that are being built.
    running: BTreeSet<i64>,
    /// How many other steps each step still waits for.
    missing: HashMap<i64, usize>,
}

impl Order {
    fn new(work: &BuildWork) -> Result<Self, sqlx::Error> {
        let (mut running, mut unfinished) = (BTreeSet::new(), BTreeSet::new());
        for derivation in &work.derivations {
            let state: WorkState = decode(&derivation.state)?;
            if state == WorkState::Building {
                running.insert(derivation.step_id);
            }
            if !state.is_finished() {
                unfinished.insert(derivation.step_id);
            }
        }
        let missing = work.inputs.iter().map(|(step, inputs)| {
            let missing = inputs.iter().filter(|input| unfinished.contains(input));
            (*step, missing.count())
        });
        Ok(Self {
            running,
            missing: missing.collect(),
        })
    }

    fn place(&self, derivation: &Derivation, state: WorkState) -> (u8, i64, usize, i64, i64) {
        let time = match state {
            WorkState::Building | WorkState::Failed => derivation.started_at.unwrap_or(i64::MAX),
            // The newest first.
            WorkState::Succeeded => -derivation.finished_at.unwrap_or_default(),
            _ => i64::from(!self.running.contains(&derivation.step_id)),
        };
        let missing = self.missing.get(&derivation.step_id).copied();
        let missing = missing.filter(|_| state == WorkState::Waiting);
        let (step, id) = (derivation.step_id, derivation.id);
        (group(state), time, missing.unwrap_or_default(), step, id)
    }
}
