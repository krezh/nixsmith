use crate::StorePath;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unexpected contents at byte {0}")]
pub struct SyntaxError(usize);

/// Reads the text format of `.drv` files.
pub(crate) struct Reader<'a> {
    contents: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    pub fn new(contents: &'a [u8]) -> Self {
        Self {
            contents,
            position: 0,
        }
    }

    pub fn expect(&mut self, text: &str) -> Result<(), SyntaxError> {
        if !self.contents[self.position..].starts_with(text.as_bytes()) {
            return Err(self.error());
        }
        self.position += text.len();
        Ok(())
    }

    /// Calls the function for each item, which has to read it completely.
    pub fn list(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<(), SyntaxError>,
    ) -> Result<(), SyntaxError> {
        self.expect("[")?;
        if self.expect("]").is_ok() {
            return Ok(());
        }
        loop {
            item(self)?;
            if self.expect("]").is_ok() {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    pub fn bytes(&mut self) -> Result<Vec<u8>, SyntaxError> {
        self.expect("\"")?;
        let mut value = Vec::new();
        loop {
            let rest = &self.contents[self.position..];
            let end = rest.iter().position(|byte| matches!(byte, b'"' | b'\\'));
            let end = end.ok_or_else(|| self.error())?;
            value.extend_from_slice(&rest[..end]);
            self.position += end + 1;
            if rest[end] == b'"' {
                return Ok(value);
            }
            let escaped = *rest.get(end + 1).ok_or_else(|| self.error())?;
            self.position += 1;
            value.push(match escaped {
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                other => other,
            });
        }
    }

    pub fn text(&mut self) -> Result<String, SyntaxError> {
        let bytes = self.bytes()?;
        String::from_utf8(bytes).map_err(|_| self.error())
    }

    pub fn store_path(&self, text: &str) -> Result<StorePath, SyntaxError> {
        let is_full = text.starts_with('/');
        let path = text.parse().ok().filter(|_| is_full);
        path.ok_or_else(|| self.error())
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn end(&self) -> Result<(), SyntaxError> {
        if self.position == self.contents.len() {
            Ok(())
        } else {
            Err(self.error())
        }
    }

    pub fn error(&self) -> SyntaxError {
        SyntaxError(self.position)
    }
}
