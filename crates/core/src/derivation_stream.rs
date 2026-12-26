use crate::StorePath;

const MAX_PATH: usize = 256;

/// Many `.drv` files in one stream. Each is its path and its contents, both with the length in
/// four bytes before them.
#[derive(Default)]
pub struct DerivationStream {
    buffer: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    #[error("a derivation is larger than 16 MiB")]
    TooLarge,
    #[error("the stream contains something that is not a store path")]
    InvalidPath,
    #[error("the stream ended in the middle of a derivation")]
    Incomplete,
}

impl DerivationStream {
    /// The largest `.drv` file.
    pub const MAX_CONTENTS: usize = 16 * 1024 * 1024;

    pub fn write(path: &StorePath, contents: &[u8], to: &mut Vec<u8>) -> Result<(), StreamError> {
        if contents.len() > Self::MAX_CONTENTS {
            return Err(StreamError::TooLarge);
        }
        for part in [path.as_str().as_bytes(), contents] {
            let length = u32::try_from(part.len()).map_err(|_| StreamError::TooLarge)?;
            to.extend(length.to_le_bytes());
            to.extend(part);
        }
        Ok(())
    }

    /// Takes the next part of the stream, and returns what is complete now.
    pub fn read(&mut self, bytes: &[u8]) -> Result<Vec<(StorePath, Vec<u8>)>, StreamError> {
        self.buffer.extend_from_slice(bytes);
        let mut complete = Vec::new();
        let mut used = 0;
        while let Some((path, rest)) = part(&self.buffer[used..], MAX_PATH)? {
            let Some((contents, rest)) = part(rest, Self::MAX_CONTENTS)? else {
                break;
            };
            let path = std::str::from_utf8(path).ok().and_then(|p| p.parse().ok());
            complete.push((path.ok_or(StreamError::InvalidPath)?, contents.to_vec()));
            used = self.buffer.len() - rest.len();
        }
        self.buffer.drain(..used);
        Ok(complete)
    }

    pub fn finish(self) -> Result<(), StreamError> {
        if self.buffer.is_empty() {
            Ok(())
        } else {
            Err(StreamError::Incomplete)
        }
    }
}

type Split<'a> = (&'a [u8], &'a [u8]);

/// The first part and what follows it, or nothing if it is not complete.
fn part(bytes: &[u8], max: usize) -> Result<Option<Split<'_>>, StreamError> {
    let Some((length, rest)) = bytes.split_first_chunk() else {
        return Ok(None);
    };
    let length = u32::from_le_bytes(*length) as usize;
    if length > max {
        return Err(StreamError::TooLarge);
    }
    Ok(rest.split_at_checked(length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivations_are_the_same_however_they_arrive() {
        let path = |name| format!("0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb-{name}.drv");
        let sent: Vec<(StorePath, Vec<u8>)> = vec![
            (path("a").parse().unwrap(), b"first".to_vec()),
            (path("b").parse().unwrap(), Vec::new()),
            (path("c").parse().unwrap(), vec![7; 1000]),
        ];
        let mut bytes = Vec::new();
        for (path, contents) in &sent {
            DerivationStream::write(path, contents, &mut bytes).unwrap();
        }
        for size in [1, 9, 100, 10_000] {
            let mut stream = DerivationStream::default();
            let mut received = Vec::new();
            for chunk in bytes.chunks(size) {
                received.extend(stream.read(chunk).unwrap());
            }
            assert_eq!(received, sent);
            assert_eq!(stream.finish(), Ok(()));
        }
    }

    #[test]
    fn bad_streams_are_refused() {
        let mut stream = DerivationStream::default();
        assert_eq!(stream.read(&[0xff; 4]), Err(StreamError::TooLarge));
        let mut stream = DerivationStream::default();
        let text = b"\x01\0\0\0x\0\0\0\0";
        assert_eq!(stream.read(text), Err(StreamError::InvalidPath));
        let mut stream = DerivationStream::default();
        assert_eq!(stream.read(&text[..3]), Ok(Vec::new()));
        assert_eq!(stream.finish(), Err(StreamError::Incomplete));
    }
}
