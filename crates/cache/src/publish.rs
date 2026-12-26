use nixsmith_core::{ContentAddressError, NewPath, StorePath, check_content_address};
use nixsmith_store::{AddPathError, AddedBy, Attempt, Database, ScopeId, Work};

use crate::{Upstream, UpstreamClient, UpstreamError};

#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    #[error("{0} is not an output of this step")]
    NotInStep(StorePath),
    #[error("an evaluator may not upload {path}: {source}")]
    NotFromContents {
        path: StorePath,
        source: ContentAddressError,
    },
    #[error("these paths have to be uploaded first: {}", names(.0))]
    MissingReferences(Vec<StorePath>),
    #[error(transparent)]
    Path(#[from] AddPathError),
    #[error(transparent)]
    Upstream(#[from] UpstreamError),
    #[error(transparent)]
    Database(#[from] nixsmith_store::Error),
}

fn names(paths: &[StorePath]) -> String {
    let names: Vec<&str> = paths.iter().map(StorePath::as_str).collect();
    names.join(", ")
}

/// Who uploads, which decides what they may upload.
#[derive(Clone, Debug)]
pub enum Uploader {
    /// Anything. The admin trusts whoever has the token.
    PushToken(String),
    /// Anything, for someone in the group that may push.
    User(String),
    /// Only the outputs of its step, or for an evaluation, only paths that follow from their
    /// contents.
    Attempt(Attempt),
}

impl Uploader {
    pub fn added_by(&self) -> AddedBy {
        match self {
            Self::PushToken(name) => AddedBy::PushToken(name.clone()),
            Self::User(name) => AddedBy::User(name.clone()),
            Self::Attempt(attempt) => AddedBy::Attempt(attempt.id),
        }
    }
}

/// Where an upload goes.
#[derive(Clone, Copy, Debug)]
pub struct Destination<'a> {
    pub scope: ScopeId,
    /// The scopes whose paths the upload may refer to.
    pub readable: &'a [ScopeId],
    pub upstreams: &'a [Upstream],
}

/// Makes uploaded files available as store paths.
#[derive(Clone, Debug)]
pub struct Publisher {
    pub database: Database,
    pub upstream_client: UpstreamClient,
}

impl Publisher {
    /// Everything the path refers to has to be in a scope the uploader may read, or in an
    /// upstream cache. So whoever sees the path can also get what it needs.
    pub async fn publish(
        &self,
        destination: Destination<'_>,
        uploader: &Uploader,
        path: &StorePath,
        new: &NewPath,
    ) -> Result<(), PublishError> {
        self.check_allowed(uploader, path, new).await?;
        let mut references = new.references.clone();
        references.retain(|reference| reference != path);
        self.check_present(destination.readable, destination.upstreams, &references)
            .await?;
        self.database
            .add_path(destination.scope, path, new, &uploader.added_by())
            .await?;
        Ok(())
    }

    /// Fails if one of the paths is neither in the scopes nor in an upstream cache.
    pub async fn check_present(
        &self,
        readable: &[ScopeId],
        upstreams: &[Upstream],
        paths: &[StorePath],
    ) -> Result<(), PublishError> {
        let missing = self.database.missing_paths(readable, paths).await?;
        let missing = self
            .upstream_client
            .record_closure(upstreams, missing)
            .await?;
        if !missing.is_empty() {
            return Err(PublishError::MissingReferences(missing));
        }
        Ok(())
    }

    async fn check_allowed(
        &self,
        uploader: &Uploader,
        path: &StorePath,
        new: &NewPath,
    ) -> Result<(), PublishError> {
        let Uploader::Attempt(attempt) = uploader else {
            return Ok(());
        };
        match attempt.work {
            Work::Step(step) => {
                if !self.database.step_builds(step, path).await? {
                    return Err(PublishError::NotInStep(path.clone()));
                }
            }
            Work::Evaluation(_) => {
                let contents = self.database.contents_hash(new.object).await?;
                check_content_address(path, new, contents).map_err(|source| {
                    PublishError::NotFromContents {
                        path: path.clone(),
                        source,
                    }
                })?;
            }
        }
        Ok(())
    }
}
