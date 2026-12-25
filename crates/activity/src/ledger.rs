use contracts::{ContractError, Projection};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use zayden_app::ledger;

/// A table that didn't match the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    pub table: &'static str,
    pub rows: u64,
}

/// Makes every total match the ledger. Returns only the tables that didn't.
pub async fn rebuild(
    pool: &PgPool,
    projections: &[Box<dyn Projection>],
) -> Result<Vec<Changed>, ContractError> {
    run(pool, projections, true).await
}

/// What `rebuild` would change. Takes the same short locks and undoes its work.
pub async fn check(
    pool: &PgPool,
    projections: &[Box<dyn Projection>],
) -> Result<Vec<Changed>, ContractError> {
    run(pool, projections, false).await
}

/// One transaction per table: writers lock several of them in orders of their own.
async fn run(
    pool: &PgPool,
    projections: &[Box<dyn Projection>],
    keep: bool,
) -> Result<Vec<Changed>, ContractError> {
    let elsewhere: Vec<&str> =
        projections.iter().flat_map(|table| table.stats()).copied().collect();
    let mut changed = Vec::new();

    let mut tx = begin(pool).await?;
    let rows = ledger::rebuild_stat_values(&mut tx, &elsewhere).await?;
    finish(tx, keep).await?;
    changed.push(Changed { table: "stat_values", rows });

    for projection in projections {
        let mut tx = begin(pool).await?;
        let rows = projection.rebuild(&mut tx).await?;
        finish(tx, keep).await?;
        changed.push(Changed { table: projection.name(), rows });
    }

    changed.retain(|table| table.rows > 0);
    Ok(changed)
}

async fn begin(pool: &PgPool) -> sqlx::Result<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    limit_wait(&mut tx).await?;
    Ok(tx)
}

/// Writers queue behind a waiting table lock, so it gives up early.
async fn limit_wait(conn: &mut PgConnection) -> sqlx::Result<()> {
    sqlx::query!("SET LOCAL lock_timeout = '5s'").execute(conn).await?;
    Ok(())
}

async fn finish(tx: Transaction<'_, Postgres>, keep: bool) -> sqlx::Result<()> {
    if keep { tx.commit().await } else { tx.rollback().await }
}
