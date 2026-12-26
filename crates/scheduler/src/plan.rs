use std::collections::{BTreeMap, BTreeSet};

use crate::MissingInputs;
use crate::bits::Bits;
use crate::needed_by::needed_by;
use crate::order::inputs_first;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// One derivation that takes long.
    Big,
    /// What several outputs need.
    Shared,
    /// An output with what only it needs.
    Output,
}

/// Derivations that one pod builds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedStep<D> {
    pub kind: StepKind,
    pub derivations: BTreeSet<D>,
}

/// What a build has to build and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan<D> {
    pub steps: Vec<PlannedStep<D>>,
    /// Derivations to wait for that an earlier step already builds.
    pub reused: BTreeSet<D>,
}

/// Divides the missing derivations into steps.
///
/// `taken` are those that an unfinished step already builds, together with everything they need.
pub fn plan<D: Copy + Ord>(
    missing: &MissingInputs<D>,
    outputs: &BTreeSet<D>,
    taken: &BTreeSet<D>,
    is_big: impl Fn(D) -> bool,
) -> Plan<D> {
    let new: MissingInputs<D> = missing
        .iter()
        .filter(|(derivation, _)| !taken.contains(derivation))
        .map(|(derivation, inputs)| (*derivation, inputs.clone()))
        .collect();
    let order = inputs_first(&new, outputs);
    let mut reused: BTreeSet<D> = outputs.intersection(taken).copied().collect();
    for derivation in &order {
        reused.extend(new[derivation].iter().filter(|input| taken.contains(input)));
    }

    let needed_by = needed_by(&new, outputs, &order);
    let is_shared = |derivation: &D| needed_by[derivation].single().is_none();
    let big: BTreeSet<D> = order
        .iter()
        .copied()
        .filter(|d| is_shared(d) && is_big(*d))
        .collect();
    let needs_big = needs_big(&new, &order, &big);

    let mut steps = Vec::new();
    let mut groups: BTreeMap<(&Bits, &Bits), BTreeSet<D>> = BTreeMap::new();
    let mut own: BTreeMap<usize, BTreeSet<D>> = BTreeMap::new();
    for (derivation, outputs) in &needed_by {
        if let Some(output) = outputs.single() {
            own.entry(output).or_default().insert(*derivation);
        } else if big.contains(derivation) {
            steps.push(PlannedStep {
                kind: StepKind::Big,
                derivations: BTreeSet::from([*derivation]),
            });
        } else {
            // Without the second part, a group could need a big derivation that needs the group.
            let group = (outputs, &needs_big[derivation]);
            groups.entry(group).or_default().insert(*derivation);
        }
    }
    steps.extend(groups.into_values().map(|derivations| PlannedStep {
        kind: StepKind::Shared,
        derivations,
    }));
    steps.extend(own.into_values().map(|derivations| PlannedStep {
        kind: StepKind::Output,
        derivations,
    }));
    Plan { steps, reused }
}

/// The big derivations that each one needs, also indirectly. They are numbered in their order.
fn needs_big<D: Copy + Ord>(
    missing: &MissingInputs<D>,
    inputs_first: &[D],
    big: &BTreeSet<D>,
) -> BTreeMap<D, Bits> {
    let numbers: BTreeMap<D, usize> = big.iter().copied().zip(0..).collect();
    let mut found: BTreeMap<D, Bits> = BTreeMap::new();
    for derivation in inputs_first {
        let mut all = Bits::new(big.len());
        for input in &missing[derivation] {
            if let Some(of_input) = found.get(input) {
                all.extend(of_input);
            }
            if let Some(number) = numbers.get(input) {
                all.insert(*number);
            }
        }
        found.insert(*derivation, all);
    }
    found
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    type Steps = Vec<(StepKind, String)>;

    fn check(edges: &[(char, &str)], outputs: &str, taken: &str, big: &str) -> (Steps, String) {
        let missing: MissingInputs<char> = edges
            .iter()
            .map(|(d, inputs)| (*d, inputs.chars().collect()))
            .collect();
        let set = |text: &str| text.chars().collect::<BTreeSet<char>>();
        let plan = plan(&missing, &set(outputs), &set(taken), |d| big.contains(d));
        let steps = plan.steps.into_iter();
        let steps = steps.map(|step| (step.kind, step.derivations.into_iter().collect()));
        (steps.collect(), plan.reused.into_iter().collect())
    }

    #[test]
    fn shared_work_comes_before_the_outputs() {
        let edges = [('a', "lx"), ('b', "l"), ('l', "c"), ('c', ""), ('x', "")];
        let (steps, _) = check(&edges, "ab", "", "");
        let expected = [
            (StepKind::Shared, "cl"),
            (StepKind::Output, "ax"),
            (StepKind::Output, "b"),
        ];
        assert_eq!(steps, expected.map(|(kind, d)| (kind, d.to_string())));
    }

    #[test]
    fn a_big_derivation_splits_the_group_around_it() {
        // `t` needs the big `k`, which needs `c`.
        let edges = [('a', "t"), ('b', "t"), ('t', "k"), ('k', "c"), ('c', "")];
        let (steps, _) = check(&edges, "ab", "", "k");
        let expected = [
            (StepKind::Big, "k"),
            (StepKind::Shared, "c"),
            (StepKind::Shared, "t"),
            (StepKind::Output, "a"),
            (StepKind::Output, "b"),
        ];
        assert_eq!(steps, expected.map(|(kind, d)| (kind, d.to_string())));
    }

    #[test]
    fn a_big_derivation_of_one_output_stays_with_it() {
        let (steps, _) = check(&[('a', "k"), ('k', "")], "a", "", "k");
        assert_eq!(steps, [(StepKind::Output, "ak".to_string())]);
    }

    #[test]
    fn work_of_unfinished_steps_is_reused() {
        // Only `l` is waited for, since the other step takes care of `c`.
        let edges = [('a', "l"), ('l', "c"), ('c', "")];
        let (steps, reused) = check(&edges, "a", "lc", "");
        assert_eq!(steps, [(StepKind::Output, "a".to_string())]);
        assert_eq!(reused, "l");
        assert_eq!(check(&edges, "a", "alc", ""), (vec![], "a".into()));
    }

    #[test]
    fn an_output_in_a_group_gets_no_step() {
        let (steps, _) = check(&[('a', "b"), ('b', "")], "ab", "", "");
        let expected = [(StepKind::Shared, "b"), (StepKind::Output, "a")];
        assert_eq!(steps, expected.map(|(kind, d)| (kind, d.to_string())));
    }

    #[test]
    fn a_large_flake_is_planned_quickly() {
        // The outputs share a chain, and each layer of it needs both of the next. One set of
        // outputs for each shared derivation would take gigabytes.
        let (outputs, shared) = (5_000u32, 20_000u32);
        let mut missing = MissingInputs::new();
        for number in 0..shared {
            let next = (number / 2 + 1) * 2;
            let inputs = [next, next + 1].into_iter().filter(|input| *input < shared);
            missing.insert(number, inputs.collect());
        }
        let outputs: BTreeSet<u32> = (shared..shared + outputs).collect();
        missing.extend(outputs.iter().map(|output| (*output, vec![0, 1])));
        let started = Instant::now();
        let plan = plan(&missing, &outputs, &BTreeSet::new(), |_| false);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(plan.steps.len(), 1 + outputs.len());
        assert_eq!(plan.steps[0].derivations.len(), shared as usize);
    }

    /// Every step is needed, none is there twice, and no steps wait for each other.
    #[test]
    fn random_graphs_give_steps_that_can_run() {
        let mut state = 1u64;
        let mut random = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) % below
        };
        for _ in 0..500 {
            let count = 5 + random(40);
            let mut missing = MissingInputs::new();
            for derivation in 0..count {
                let inputs = (0..random(4)).map(|_| derivation + 1 + random(6));
                missing.insert(derivation, inputs.filter(|input| *input < count).collect());
            }
            let outputs: BTreeSet<u64> = (0..1 + random(5)).map(|_| random(count)).collect();
            let big: BTreeSet<u64> = (0..random(5)).map(|_| random(count)).collect();
            let first = plan(&missing, &outputs, &BTreeSet::new(), |d| big.contains(&d));

            let mut step_of = BTreeMap::new();
            for (number, step) in first.steps.iter().enumerate() {
                for derivation in &step.derivations {
                    assert_eq!(step_of.insert(*derivation, number), None);
                }
            }
            let all: BTreeSet<u64> = step_of.keys().copied().collect();
            let needed = inputs_first(&missing, &outputs);
            assert_eq!(all, needed.into_iter().collect());

            let mut waits = vec![BTreeSet::new(); first.steps.len()];
            for (derivation, number) in &step_of {
                let others = missing[derivation].iter().map(|input| step_of[input]);
                waits[*number].extend(others.filter(|other| other != number));
            }
            let mut done = BTreeSet::new();
            while done.len() < waits.len() {
                let before = done.len();
                for (number, waits) in waits.iter().enumerate() {
                    if waits.is_subset(&done) {
                        done.insert(number);
                    }
                }
                assert!(done.len() > before, "{missing:?} {outputs:?} {big:?}");
            }
        }
    }
}
