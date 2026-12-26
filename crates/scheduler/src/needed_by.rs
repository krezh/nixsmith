use std::collections::{BTreeMap, BTreeSet};

use crate::MissingInputs;
use crate::bits::Bits;

/// Which outputs need each derivation, also indirectly. The outputs are numbered in their order.
///
/// Outputs with the same derivation count as one, since it is only built once anyway.
pub(crate) fn needed_by<D: Copy + Ord>(
    missing: &MissingInputs<D>,
    outputs: &BTreeSet<D>,
    inputs_first: &[D],
) -> BTreeMap<D, Bits> {
    let nobody = Bits::new(outputs.len());
    let mut needed_by: BTreeMap<D, Bits> = inputs_first
        .iter()
        .map(|derivation| (*derivation, nobody.clone()))
        .collect();
    for (number, output) in outputs.iter().enumerate() {
        if let Some(outputs) = needed_by.get_mut(output) {
            outputs.insert(number);
        }
    }
    for derivation in inputs_first.iter().rev() {
        let outputs = needed_by[derivation].clone();
        for input in &missing[derivation] {
            if let Some(of_input) = needed_by.get_mut(input) {
                of_input.extend(&outputs);
            }
        }
    }
    needed_by
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::inputs_first;

    fn check(edges: &[(char, &str)], outputs: &str, expected: &[(char, &str)]) {
        let missing: MissingInputs<char> = edges
            .iter()
            .map(|(d, inputs)| (*d, inputs.chars().collect()))
            .collect();
        let numbers: BTreeSet<char> = outputs.chars().collect();
        let found = needed_by(&missing, &numbers, &inputs_first(&missing, &numbers));
        let expected = expected.iter().map(|(derivation, by)| {
            let mut bits = Bits::new(numbers.len());
            for output in by.chars() {
                bits.insert(numbers.iter().position(|o| *o == output).unwrap());
            }
            (*derivation, bits)
        });
        assert_eq!(found, expected.collect());
    }

    #[test]
    fn what_two_outputs_need_is_needed_by_both() {
        // `l` needs `c`, and only `a` needs `x`.
        let edges = [('a', "lx"), ('b', "l"), ('l', "c"), ('c', ""), ('x', "")];
        let expected = [('a', "a"), ('b', "b"), ('l', "ab"), ('c', "ab"), ('x', "a")];
        check(&edges, "ab", &expected);
    }

    #[test]
    fn what_a_cache_has_is_left_out() {
        // Both need `l`, which is not missing.
        check(&[('a', "l"), ('b', "l")], "ab", &[('a', "a"), ('b', "b")]);
    }

    #[test]
    fn an_output_can_be_needed_by_another() {
        check(&[('a', "b"), ('b', "")], "ab", &[('a', "a"), ('b', "ab")]);
    }
}
