/// A set of numbers below a limit, with one bit for each. Only sets with the same limit go together.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Bits(Vec<u64>);

impl Bits {
    pub fn new(limit: usize) -> Self {
        Self(vec![0; limit.div_ceil(64)])
    }

    pub fn insert(&mut self, number: usize) {
        self.0[number / 64] |= 1 << (number % 64);
    }

    pub fn extend(&mut self, other: &Self) {
        for (own, other) in self.0.iter_mut().zip(&other.0) {
            *own |= other;
        }
    }

    /// The number in the set, if there is exactly one.
    pub fn single(&self) -> Option<usize> {
        let mut used = self.0.iter().enumerate().filter(|(_, bits)| **bits != 0);
        let (position, bits) = used.next()?;
        let is_single = bits.is_power_of_two() && used.next().is_none();
        is_single.then(|| position * 64 + bits.trailing_zeros() as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(numbers: &[usize]) -> Bits {
        let mut bits = Bits::new(130);
        for number in numbers {
            bits.insert(*number);
        }
        bits
    }

    #[test]
    fn a_single_number_is_found() {
        for number in [0, 63, 64, 129] {
            assert_eq!(bits(&[number]).single(), Some(number));
        }
        for several in [&[][..], &[1, 2], &[1, 129]] {
            assert_eq!(bits(several).single(), None);
        }
    }

    #[test]
    fn sets_can_be_joined() {
        let mut joined = bits(&[1, 70]);
        joined.extend(&bits(&[70, 128]));
        assert_eq!(joined, bits(&[1, 70, 128]));
    }
}
