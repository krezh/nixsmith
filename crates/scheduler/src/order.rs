use std::collections::{BTreeMap, BTreeSet};

/// The derivations that have to be built, each with those of its inputs that are missing too.
pub type MissingInputs<D> = BTreeMap<D, Vec<D>>;

/// Everything that has to be built for the outputs, each derivation after all its inputs.
pub(crate) fn inputs_first<D: Copy + Ord>(
    missing: &MissingInputs<D>,
    outputs: &BTreeSet<D>,
) -> Vec<D> {
    let (mut seen, mut order) = (BTreeSet::new(), Vec::new());
    let mut open: Vec<(D, bool)> = outputs.iter().map(|output| (*output, false)).collect();
    while let Some((derivation, inputs_done)) = open.pop() {
        let Some(inputs) = missing.get(&derivation) else {
            continue;
        };
        if inputs_done {
            order.push(derivation);
        } else if seen.insert(derivation) {
            open.push((derivation, true));
            open.extend(inputs.iter().map(|input| (*input, false)));
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_comes_once_and_after_its_inputs() {
        // `z` is missing, but nothing needs it. `y` is not missing.
        let missing = MissingInputs::from([
            ('a', vec!['b', 'c']),
            ('b', vec!['c']),
            ('c', vec!['y']),
            ('z', vec![]),
        ]);
        let order = inputs_first(&missing, &BTreeSet::from(['a', 'b']));
        assert_eq!(order, ['c', 'b', 'a']);
    }
}
