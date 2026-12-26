use crate::derivation_text::{Reader, SyntaxError};

/// What Nix runs to build a derivation, as its `.drv` file says. Values can be any bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub outputs: Vec<RecipeOutput>,
    pub system: Vec<u8>,
    pub builder: Vec<u8>,
    pub arguments: Vec<Vec<u8>>,
    pub environment: Vec<(Vec<u8>, Vec<u8>)>,
}

/// The fields of an output, which are empty if they do not apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeOutput {
    pub name: Vec<u8>,
    pub path: Vec<u8>,
    pub hash_algorithm: Vec<u8>,
    pub hash: Vec<u8>,
}

impl Recipe {
    /// Only for files that the server has checked, since this checks nothing but the format.
    pub fn read(contents: &[u8]) -> Result<Self, SyntaxError> {
        let mut reader = Reader::new(contents);
        let mut outputs = Vec::new();
        let mut arguments = Vec::new();
        let mut environment = Vec::new();
        reader.expect("Derive(")?;
        reader.list(|reader| {
            reader.expect("(")?;
            let name = reader.bytes()?;
            reader.expect(",")?;
            let path = reader.bytes()?;
            reader.expect(",")?;
            let hash_algorithm = reader.bytes()?;
            reader.expect(",")?;
            let hash = reader.bytes()?;
            outputs.push(RecipeOutput {
                name,
                path,
                hash_algorithm,
                hash,
            });
            reader.expect(")")
        })?;
        reader.expect(",")?;
        // What it needs comes from the server, which knows the paths.
        reader.list(|reader| {
            reader.expect("(")?;
            reader.bytes()?;
            reader.expect(",")?;
            reader.list(|reader| reader.bytes().map(drop))?;
            reader.expect(")")
        })?;
        reader.expect(",")?;
        reader.list(|reader| reader.bytes().map(drop))?;
        reader.expect(",")?;
        let system = reader.bytes()?;
        reader.expect(",")?;
        let builder = reader.bytes()?;
        reader.expect(",")?;
        reader.list(|reader| {
            arguments.push(reader.bytes()?);
            Ok(())
        })?;
        reader.expect(",")?;
        reader.list(|reader| {
            reader.expect("(")?;
            let name = reader.bytes()?;
            reader.expect(",")?;
            environment.push((name, reader.bytes()?));
            reader.expect(")")
        })?;
        reader.expect(")")?;
        reader.end()?;
        Ok(Self {
            outputs,
            system,
            builder,
            arguments,
            environment,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_runs_is_read() {
        let text = br#"Derive([("out","/nix/store/x","r:sha256","ab")],[("/nix/store/i.drv",["out"])],["/nix/store/s"],"x86_64-linux","/bin/sh",["-c","echo \"a\"\n"],[("a","1"),("b","")])"#;
        let recipe = Recipe::read(text).unwrap();
        let bytes = |text: &str| text.as_bytes().to_vec();
        let output = RecipeOutput {
            name: bytes("out"),
            path: bytes("/nix/store/x"),
            hash_algorithm: bytes("r:sha256"),
            hash: bytes("ab"),
        };
        assert_eq!(recipe.outputs, [output]);
        assert_eq!(recipe.builder, b"/bin/sh");
        assert_eq!(recipe.arguments, [bytes("-c"), bytes("echo \"a\"\n")]);
        let environment = [(bytes("a"), bytes("1")), (bytes("b"), bytes(""))];
        assert_eq!(recipe.environment, environment);
        assert!(Recipe::read(&text[..text.len() - 1]).is_err());
    }
}
