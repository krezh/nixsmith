use sqlx::postgres::PgListener;
use uuid::Uuid;

use crate::Database;

/// The channel that the triggers in the schema use too.
pub(crate) const CHANNEL: &str = "nixsmith";

/// Something that changed in the database, in this replica or another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Any build, or what one waits for.
    Builds,
    /// How much memory a pod has or uses.
    Memory,
    /// Which repos are defined.
    Settings,
    /// A repo should be compared with its git host earlier than planned.
    Checks,
    /// A push is complete, or its name was forgotten.
    Pushes,
    /// The logs of an attempt got more lines.
    Log(Uuid),
    /// Something was missed, so anything may have changed.
    Unknown,
}

pub struct Changes(PgListener);

impl Database {
    /// Takes one connection for as long as it is used.
    pub async fn changes(&self) -> Result<Changes, sqlx::Error> {
        let mut listener = PgListener::connect_with(self.pool()).await?;
        listener.listen(CHANNEL).await?;
        Ok(Changes(listener))
    }
}

impl Changes {
    pub async fn next(&mut self) -> Result<Change, sqlx::Error> {
        let Some(notification) = self.0.try_recv().await? else {
            return Ok(Change::Unknown);
        };
        Ok(match notification.payload() {
            "builds" => Change::Builds,
            "memory" => Change::Memory,
            "settings" => Change::Settings,
            "checks" => Change::Checks,
            "pushes" => Change::Pushes,
            attempt => attempt.parse().map_or(Change::Unknown, Change::Log),
        })
    }
}
