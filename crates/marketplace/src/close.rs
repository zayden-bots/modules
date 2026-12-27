use sqlx::PgPool;
use zayden_app::reputation::Member;

use crate::log;
use crate::store::{self, CloseReason, Listing};

pub(crate) async fn one(
    pool: &PgPool,
    listing: i64,
    reason: CloseReason,
) -> sqlx::Result<Option<Listing>> {
    let mut tx = pool.begin().await?;
    let closed = store::close(&mut tx, listing, reason).await?;
    if let Some(listing) = &closed {
        log::closed(&mut tx, listing, reason).await?;
    }
    tx.commit().await?;
    Ok(closed)
}

pub(crate) async fn all_of(
    pool: &PgPool,
    owner: Member,
    reason: CloseReason,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for listing in store::close_all(&mut tx, owner, reason).await? {
        log::closed(&mut tx, &listing, reason).await?;
    }
    tx.commit().await
}
