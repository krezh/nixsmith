use nixsmith_core::Sha256Hash;
use sha2::{Digest, Sha256};

/// Everything in a single file's NAR before the size of its contents.
const START: &[u8] = b"\x0d\0\0\0\0\0\0\0nix-archive-1\0\0\0\
    \x01\0\0\0\0\0\0\0(\0\0\0\0\0\0\0\
    \x04\0\0\0\0\0\0\0type\0\0\0\0\
    \x07\0\0\0\0\0\0\0regular\0\
    \x08\0\0\0\0\0\0\0contents";
/// Everything after the contents and their padding.
const END: &[u8] = b"\x01\0\0\0\0\0\0\0)\0\0\0\0\0\0\0";
const HEAD_LENGTH: usize = START.len() + 8;

/// Hashes the contents of a NAR that holds one file, while it streams past. Other NARs, also
/// those with an executable file, have no result.
#[derive(Default)]
pub struct FileContents {
    head: Vec<u8>,
    remaining: u64,
    padding: usize,
    hash: Sha256,
    tail: Vec<u8>,
    is_other: bool,
}

impl FileContents {
    pub fn add(&mut self, mut bytes: &[u8]) {
        if self.is_other {
            return;
        }
        if self.head.len() < HEAD_LENGTH {
            let count = bytes.len().min(HEAD_LENGTH - self.head.len());
            self.head.extend_from_slice(&bytes[..count]);
            bytes = &bytes[count..];
            if self.head.len() < HEAD_LENGTH {
                return;
            }
            let (start, size) = self.head.split_at(START.len());
            if start != START {
                self.is_other = true;
                return;
            }
            self.remaining = u64::from_le_bytes(size.try_into().unwrap_or_default());
            self.padding = (self.remaining.wrapping_neg() % 8) as usize;
        }
        let count = usize::try_from(self.remaining).map_or(bytes.len(), |r| r.min(bytes.len()));
        self.hash.update(&bytes[..count]);
        self.remaining -= count as u64;
        self.tail.extend_from_slice(&bytes[count..]);
        self.is_other = self.tail.len() > self.padding + END.len();
    }

    pub fn finish(self) -> Option<Sha256Hash> {
        let is_complete = !self.is_other
            && self.head.len() == HEAD_LENGTH
            && self.remaining == 0
            && self.tail.len() == self.padding + END.len()
            && self.tail[..self.padding].iter().all(|byte| *byte == 0)
            && self.tail[self.padding..] == *END;
        is_complete.then(|| Sha256Hash(self.hash.finalize().into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nar(contents: &[u8]) -> Vec<u8> {
        let mut nar = START.to_vec();
        nar.extend((contents.len() as u64).to_le_bytes());
        nar.extend(contents);
        nar.resize(nar.len().next_multiple_of(8), 0);
        nar.extend(END);
        nar
    }

    fn contents_hash(nar: &[u8], chunk: usize) -> Option<Sha256Hash> {
        let mut contents = FileContents::default();
        nar.chunks(chunk).for_each(|bytes| contents.add(bytes));
        contents.finish()
    }

    #[test]
    fn the_nar_is_the_one_nix_makes() {
        // The hash that Nix gives to the NAR of a file with this text.
        let hash = Sha256Hash(Sha256::digest(nar(b"example\n")).into());
        assert_eq!(
            hash.to_string(),
            "sha256:0g5zlrilklcqa8vajq0sii9vbmniinyfgwfbyg07mhrqn1fifmqy"
        );
    }

    #[test]
    fn contents_are_found_however_they_arrive() {
        for contents in [&b""[..], b"example\n", b"example", &[1; 1000]] {
            let expected = Some(Sha256Hash(Sha256::digest(contents).into()));
            for chunk in [1, 7, 100, 10_000] {
                assert_eq!(contents_hash(&nar(contents), chunk), expected);
            }
        }
    }

    #[test]
    fn anything_unusual_has_no_result() {
        let good = nar(b"example");
        let mut longer = good.clone();
        longer.push(0);
        let mut padded = good.clone();
        padded[HEAD_LENGTH + 7] = 1;
        let mut huge = good.clone();
        huge[START.len()..HEAD_LENGTH].fill(0xff);
        let cut_off = &good[..good.len() - 1];
        for nar in [&longer[..], &padded, &huge, cut_off, b"", b"other"] {
            assert_eq!(contents_hash(nar, 16), None);
        }
    }
}
