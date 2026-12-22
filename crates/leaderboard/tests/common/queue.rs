use serde::de::DeserializeOwned;
use sqlx::PgPool;

#[derive(Debug)]
pub(crate) struct Queued<T> {
    pub application: i64,
    pub key: String,
    pub payload: T,
}

/// Removes the queued tasks of one kind, as the poller does once they have run.
pub(crate) async fn take_tasks<T: DeserializeOwned>(
    pool: &PgPool,
    kind: &str,
) -> sqlx::Result<Vec<Queued<T>>> {
    let rows = sqlx::query!(
        r#"WITH taken AS (
               DELETE FROM scheduled_tasks WHERE kind = $1
               RETURNING application_id, key, payload
           )
           SELECT application_id AS "application!", key AS "key!", payload AS "payload!"
           FROM taken ORDER BY key, application_id"#,
        kind
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| {
            let payload = serde_json::from_value(row.payload)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            Ok(Queued { application: row.application, key: row.key, payload })
        })
        .collect()
}
