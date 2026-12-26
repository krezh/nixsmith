use serde::{Deserialize, Serialize};

/// What the command line program sends after the login in the browser.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct UseLoginCode {
    pub code: String,
    /// The browser only got its hash.
    pub secret: String,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ProgramSession {
    /// Goes into each request as a bearer token.
    pub token: String,
    /// In seconds.
    pub expires_in: u64,
}
