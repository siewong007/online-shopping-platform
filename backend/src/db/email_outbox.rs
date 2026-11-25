use anyhow::Result;
use sqlx::{FromRow, PgPool};

#[derive(Debug, Clone, FromRow)]
pub struct QueuedEmail {
    pub id: i64,
    pub recipient: String,
    pub subject: String,
    pub body: String,
}

pub async fn enqueue_email(
    pool: &PgPool,
    recipient: &str,
    subject: &str,
    body: &str,
) -> Result<()> {
    sqlx::query(
        r#"
        INSERT INTO email_outbox (recipient, subject, body)
        VALUES ($1, $2, $3)
        "#,
    )
    .bind(recipient)
    .bind(subject)
    .bind(body)
    .execute(pool)
    .await?;
    Ok(())
}

/// Claims the next batch of due emails. `FOR UPDATE SKIP LOCKED` keeps concurrent passes from
/// double-sending; the locks live only for this transaction, the row status is what persists.
pub async fn claim_due_emails(pool: &PgPool) -> Result<Vec<QueuedEmail>> {
    let rows = sqlx::query_as::<_, QueuedEmail>(
        r#"
        UPDATE email_outbox
        SET status = 'sending',
            next_attempt_at = now() + interval '5 minutes'
        WHERE id IN (
            SELECT id
            FROM email_outbox
            WHERE status NOT IN ('sent', 'failed')
              AND attempts < 5
              AND next_attempt_at <= now()
            ORDER BY id
            LIMIT 20
            FOR UPDATE SKIP LOCKED
        )
        RETURNING id, recipient, subject, body
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn mark_email_sent(pool: &PgPool, id: i64) -> Result<()> {
    sqlx::query(
        r#"
        UPDATE email_outbox
        SET status = 'sent', sent_at = now(), last_error = '', body = ''
        WHERE id = $1
        "#,
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Records a failed attempt with an exponential backoff (`2^attempts` minutes). After five
/// attempts the status flips to terminal `failed` and redacts the message body; returns that status.
pub async fn mark_email_failed(pool: &PgPool, id: i64, error: &str) -> Result<String> {
    let (status,): (String,) = sqlx::query_as(
        r#"
        UPDATE email_outbox
        SET attempts = attempts + 1,
            last_error = $2,
            status = CASE WHEN attempts + 1 >= 5 THEN 'failed' ELSE 'queued' END,
            body = CASE WHEN attempts + 1 >= 5 THEN '' ELSE body END,
            next_attempt_at = now() + make_interval(mins => (2 ^ (attempts + 1))::int)
        WHERE id = $1
        RETURNING status
        "#,
    )
    .bind(id)
    .bind(error)
    .fetch_one(pool)
    .await?;
    Ok(status)
}

pub async fn prune_old_outbox_emails(pool: &PgPool) -> Result<()> {
    sqlx::query(
        r#"
        DELETE FROM email_outbox
        WHERE status IN ('sent', 'failed')
          AND created_at < now() - interval '7 days'
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        UPDATE email_outbox
        SET body = '',
            status = CASE WHEN status IN ('sent', 'failed') THEN status ELSE 'failed' END,
            last_error = CASE
                WHEN status IN ('sent', 'failed') THEN last_error
                ELSE 'Password reset link expired before delivery'
            END
        WHERE (body <> '' OR status NOT IN ('sent', 'failed'))
          AND subject LIKE 'Reset your % password'
          AND created_at < now() - interval '1 hour'
        "#,
    )
    .execute(pool)
    .await?;

    Ok(())
}
