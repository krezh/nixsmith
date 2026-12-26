use std::collections::{HashMap, HashSet};

use bytes::Bytes;
use futures::Stream;
use nixsmith_core::{Derivation, InputHash, OutputPathError, StorePath};
use nixsmith_store::{Database, NewDerivation, SaveDerivationsError, ScopeId};

use crate::ReceiveDerivationsError;
use crate::derivation_upload::DerivationUpload;

/// How much is saved at once.
const BATCH_BYTES: usize = 4 * 1024 * 1024;

/// Adds the graph in a compressed stream of `.drv` files to a scope. What a derivation needs has
/// to come before it, unless a readable scope has it. The files themselves are not kept.
///
/// The graph is read from the files and every path is calculated again, so nobody can upload a
/// wrong one.
pub async fn receive_derivations<E>(
    database: &Database,
    scope: ScopeId,
    readable: &[ScopeId],
    body: impl Stream<Item = Result<Bytes, E>> + Send,
) -> Result<(), ReceiveDerivationsError>
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let mut upload = DerivationUpload::new(body);
    let mut batch = Vec::new();
    let mut size = 0;
    while let Some(files) = upload.next().await? {
        for (path, contents) in files {
            // Checked at once, so that nobody can fill the memory with files of no size.
            match Derivation::read(&path, &contents) {
                Ok(derivation) => {
                    size += contents.len();
                    batch.push((path, contents, derivation));
                }
                Err(source) => return Err(ReceiveDerivationsError::Invalid { path, source }),
            }
        }
        if size >= BATCH_BYTES {
            save(database, scope, readable, std::mem::take(&mut batch)).await?;
            size = 0;
        }
    }
    save(database, scope, readable, batch).await
}

async fn save(
    database: &Database,
    scope: ScopeId,
    readable: &[ScopeId],
    parsed: Vec<(StorePath, Vec<u8>, Derivation)>,
) -> Result<(), ReceiveDerivationsError> {
    let own: HashSet<&StorePath> = parsed.iter().map(|(path, ..)| path).collect();
    let inputs = parsed.iter().flat_map(|(.., d)| d.inputs.keys());
    let others: HashSet<&StorePath> = inputs.filter(|path| !own.contains(path)).collect();
    let others: Vec<StorePath> = others.into_iter().cloned().collect();
    let hashes = database.input_hashes(readable, &others).await;
    let mut hashes = hashes.map_err(SaveDerivationsError::Database)?;

    let mut new = Vec::with_capacity(parsed.len());
    for (path, contents, derivation) in parsed {
        let input_hash = check_outputs(&path, &contents, &derivation, &hashes)?;
        hashes.insert(path.clone(), input_hash);
        new.push(NewDerivation {
            path,
            derivation,
            input_hash,
        });
    }
    database.save_derivations(scope, readable, &new).await?;
    Ok(())
}

fn check_outputs(
    path: &StorePath,
    contents: &[u8],
    derivation: &Derivation,
    hashes: &HashMap<StorePath, InputHash>,
) -> Result<InputHash, ReceiveDerivationsError> {
    let checked = derivation.check_outputs(path, contents, |input| hashes.get(input).copied());
    checked.map_err(|error| match error {
        OutputPathError::UnknownInput(input) => SaveDerivationsError::MissingInput(input).into(),
        source => ReceiveDerivationsError::Outputs {
            path: path.clone(),
            source,
        },
    })
}
