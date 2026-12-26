use std::collections::{BTreeMap, BTreeSet};

use crate::MissingInputs;
use crate::order::inputs_first;

/// Finds the outputs that cannot be built because they need a derivation that no pod can build,
/// each with one such derivation.
pub fn blocked<D: Copy + Ord>(
    missing: &MissingInputs<D>,
    outputs: &BTreeSet<D>,
    is_supported: impl Fn(D) -> bool,
) -> BTreeMap<D, D> {
    let mut blocked = BTreeMap::new();
    for derivation in inputs_first(missing, outputs) {
        let by = if is_supported(derivation) {
            let mut inputs = missing[&derivation].iter();
            inputs.find_map(|input| blocked.get(input).copied())
        } else {
            Some(derivation)
        };
        blocked.extend(by.map(|by| (derivation, by)));
    }
    blocked.retain(|derivation, _| outputs.contains(derivation));
    blocked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_outputs_that_need_it_are_blocked() {
        // `a` needs `x` through `l`. `b` needs `y`, which a cache has.
        let missing = MissingInputs::from([
            ('a', vec!['l']),
            ('l', vec!['x']),
            ('x', vec![]),
            ('b', vec!['y']),
        ]);
        let blocked = blocked(&missing, &BTreeSet::from(['a', 'b']), |d| {
            d != 'x' && d != 'y'
        });
        assert_eq!(blocked, BTreeMap::from([('a', 'x')]));
    }
}
