/// How far the code behind a build is trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrustLevel {
    Trusted,
    Untrusted,
}
