use sqlx::{FromRow, query, query_as};

use crate::Database;

/// What was last set up on a git host. Without a repo, it is the webhook that all repos share.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebhookState {
    /// Its id on the host.
    pub host_id: Option<String>,
    /// The server that the id belongs to.
    pub host_url: Option<String>,
    pub rotation: u32,
    /// The one before, while events signed with it may still arrive.
    pub previous_rotation: Option<u32>,
    pub secret_fingerprint: Option<String>,
}

/// A webhook that the git host has as wanted.
#[derive(Clone, Copy, Debug)]
pub struct ReadyWebhook<'a> {
    pub host_id: &'a str,
    pub host_url: &'a str,
    pub rotation: u32,
    pub secret_fingerprint: &'a str,
}

/// A webhook of a repo that is no longer defined.
#[derive(Clone, Debug, FromRow, PartialEq, Eq)]
pub struct LeftoverWebhook {
    pub repo_id: i64,
    pub git_host: String,
    pub owner: String,
    pub name: String,
    pub host_id: String,
    pub host_url: String,
    /// Whether removing it was tried for a day.
    pub is_old: bool,
}

type Row = (
    Option<String>,
    Option<String>,
    i32,
    Option<i32>,
    Option<String>,
);

impl Database {
    pub async fn webhook(
        &self,
        git_host: &str,
        repo: Option<i64>,
    ) -> Result<Option<WebhookState>, sqlx::Error> {
        let row: Option<Row> = query_as(
            "SELECT host_id, host_url, rotation,
                 CASE WHEN rotated_at > now() - interval '1 day' THEN previous_rotation END,
                 secret_fingerprint
             FROM webhooks WHERE git_host = $1 AND repo_id IS NOT DISTINCT FROM $2",
        )
        .bind(git_host)
        .bind(repo)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(
            |(host_id, host_url, rotation, previous, secret_fingerprint)| {
                let previous_rotation = previous.map(i32::cast_unsigned);
                WebhookState {
                    host_id,
                    host_url,
                    rotation: rotation.cast_unsigned(),
                    previous_rotation,
                    secret_fingerprint,
                }
            },
        ))
    }

    /// Notes that the git host now has the webhook as wanted.
    pub async fn webhook_ready(
        &self,
        git_host: &str,
        repo: Option<i64>,
        ready: &ReadyWebhook<'_>,
    ) -> Result<(), sqlx::Error> {
        query(
            "INSERT INTO webhooks
                 (git_host, repo_id, host_id, host_url, rotation, secret_fingerprint, state, checked_at)
             VALUES ($1, $2, $3, $4, $5, $6, 'ready', now())
             ON CONFLICT (git_host, repo_id) DO UPDATE SET
                 host_id = excluded.host_id,
                 host_url = excluded.host_url,
                 previous_rotation = CASE WHEN webhooks.rotation = excluded.rotation
                     THEN webhooks.previous_rotation ELSE webhooks.rotation END,
                 rotated_at = CASE WHEN webhooks.rotation = excluded.rotation
                     THEN webhooks.rotated_at ELSE now() END,
                 rotation = excluded.rotation,
                 secret_fingerprint = excluded.secret_fingerprint,
                 state = 'ready', reason = NULL, checked_at = now()",
        )
        .bind(git_host)
        .bind(repo)
        .bind(ready.host_id)
        .bind(ready.host_url)
        .bind(ready.rotation.cast_signed())
        .bind(ready.secret_fingerprint)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn webhook_failed(
        &self,
        git_host: &str,
        repo: Option<i64>,
        reason: &str,
    ) -> Result<(), sqlx::Error> {
        query(
            "INSERT INTO webhooks (git_host, repo_id, state, reason, checked_at)
             VALUES ($1, $2, 'failed', $3, now())
             ON CONFLICT (git_host, repo_id) DO UPDATE SET
                 state = 'failed', reason = excluded.reason, checked_at = now()",
        )
        .bind(git_host)
        .bind(repo)
        .bind(reason)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Webhooks to remove now. One that could not be removed returns after a minute.
    pub async fn leftover_webhooks(&self) -> Result<Vec<LeftoverWebhook>, sqlx::Error> {
        query_as(
            "SELECT repo_id, webhooks.git_host, owner, name, host_id, host_url,
                 inactive_since < now() - interval '1 day' AS is_old
             FROM webhooks JOIN repos ON repos.id = repo_id
             WHERE inactive_since IS NOT NULL AND num_nulls(host_id, host_url) = 0
                 AND (state <> 'failed' OR checked_at < now() - interval '1 minute'
                     OR checked_at < inactive_since)",
        )
        .fetch_all(self.pool())
        .await
    }

    pub async fn forget_webhook(&self, repo: i64) -> Result<(), sqlx::Error> {
        query("DELETE FROM webhooks WHERE repo_id = $1")
            .bind(repo)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}
