use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::problem::Problem;

/// The last server that was used for a login. Kept in a file that only the user can read.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Session {
    pub server: String,
    /// Nothing after a logout.
    pub login: Option<Login>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Login {
    pub token: String,
    /// In seconds since 1970.
    pub expires_at: i64,
}

impl Session {
    pub fn load() -> Result<Option<Self>, Problem> {
        let path = path()?;
        match fs::read(&path) {
            // A file that cannot be read is replaced by the next login.
            Ok(json) => Ok(serde_json::from_slice(&json).ok()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(problem(&path, error)),
        }
    }

    pub fn save(&self) -> Result<(), Problem> {
        let path = path()?;
        self.write(&path).map_err(|error| problem(&path, error))
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Moved into place, so that no other program sees half of it.
        let new = path.with_extension(format!("{}.new", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        fs::rename(&new, path)
    }
}

/// `$XDG_STATE_HOME/nixsmith/session.json`
fn path() -> Result<PathBuf, Problem> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    let folder = state.or_else(|| Some(env::home_dir()?.join(".local/state")));
    let folder = folder.ok_or_else(|| {
        let error = io::Error::new(ErrorKind::NotFound, "there is no home directory");
        problem(Path::new("~/.local/state"), error)
    })?;
    Ok(folder.join("nixsmith/session.json"))
}

fn problem(path: &Path, source: io::Error) -> Problem {
    Problem::Session {
        path: path.display().to_string(),
        source,
    }
}
