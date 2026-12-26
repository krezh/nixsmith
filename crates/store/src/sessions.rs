use std::time::Duration;

use sqlx::{FromRow, PgConnection, query, query_as};

use crate::Database;
use crate::token::{hash, new_token};

/// The program picks its code up at once.
const CODE_LIFETIME: Duration = Duration::from_secs(60);

/// Someone who is logged in.
#[derive(Clone, Debug, FromRow, PartialEq, Eq)]
pub struct Session {
    pub display_name: String,
    /// Whether they were in the group that may act when they logged in.
    pub may_act: bool,
}

/// Someone who just logged in.
#[derive(Clone, Debug, FromRow, PartialEq, Eq)]
pub struct NewSession {
    /// How the OIDC provider calls them.
    pub subject: String,
    pub display_name: String,
    pub may_act: bool,
}

impl Database {
    /// Nothing once the session has expired.
    pub async fn session(&self, token: &str) -> Result<Option<Session>, sqlx::Error> {
        query_as(
            "SELECT display_name, may_act FROM sessions
             WHERE token_hash = $1 AND expires_at > now()",
        )
        .bind(hash(token))
        .fetch_optional(self.pool())
        .await
    }

    /// Returns the token. Only its hash is stored, so this is the only time it can be seen.
    pub async fn start_session(
        &self,
        new: &NewSession,
        lifetime: Duration,
    ) -> Result<String, sqlx::Error> {
        let mut connection = self.pool().acquire().await?;
        start_session(&mut connection, new, lifetime).await
    }

    pub async fn end_session(&self, token: &str) -> Result<(), sqlx::Error> {
        query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(hash(token))
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Returns a code for a program on the user's machine. The challenge is the hash of a secret
    /// that the program has to show together with the code.
    pub async fn new_login_code(
        &self,
        new: &NewSession,
        challenge: [u8; 32],
    ) -> Result<String, sqlx::Error> {
        let code = new_token()?;
        query("DELETE FROM login_codes WHERE expires_at <= now()")
            .execute(self.pool())
            .await?;
        query(
            "INSERT INTO login_codes
                 (code_hash, challenge, subject, display_name, may_act, expires_at)
             VALUES ($1, $2, $3, $4, $5, now() + $6 * interval '1 second')",
        )
        .bind(hash(&code))
        .bind(&challenge[..])
        .bind(&new.subject)
        .bind(&new.display_name)
        .bind(new.may_act)
        .bind(CODE_LIFETIME.as_secs_f64())
        .execute(self.pool())
        .await?;
        Ok(code)
    }

    /// Returns the token of a new session. Every code works once, also if the secret is wrong.
    pub async fn use_login_code(
        &self,
        code: &str,
        secret: &str,
        lifetime: Duration,
    ) -> Result<Option<String>, sqlx::Error> {
        #[derive(FromRow)]
        struct Found {
            challenge: Vec<u8>,
            #[sqlx(flatten)]
            new: NewSession,
        }
        let mut transaction = self.pool().begin().await?;
        let found: Option<Found> = query_as(
            "DELETE FROM login_codes WHERE code_hash = $1 AND expires_at > now()
             RETURNING challenge, subject, display_name, may_act",
        )
        .bind(hash(code))
        .fetch_optional(&mut *transaction)
        .await?;
        let found = found.filter(|found| found.challenge == hash(secret));
        let token = match found {
            Some(found) => Some(start_session(&mut transaction, &found.new, lifetime).await?),
            None => None,
        };
        transaction.commit().await?;
        Ok(token)
    }
}

/// Also removes the sessions that have expired.
async fn start_session(
    connection: &mut PgConnection,
    new: &NewSession,
    lifetime: Duration,
) -> Result<String, sqlx::Error> {
    let token = new_token()?;
    query("DELETE FROM sessions WHERE expires_at <= now()")
        .execute(&mut *connection)
        .await?;
    query(
        "INSERT INTO sessions (token_hash, subject, display_name, may_act, expires_at)
         VALUES ($1, $2, $3, $4, now() + $5 * interval '1 second')",
    )
    .bind(hash(&token))
    .bind(&new.subject)
    .bind(&new.display_name)
    .bind(new.may_act)
    .bind(lifetime.as_secs_f64())
    .execute(connection)
    .await?;
    Ok(token)
}
