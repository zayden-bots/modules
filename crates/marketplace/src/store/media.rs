use sqlx::PgConnection;

use super::listings::{Listing, get};

/// The most posts that are named for one new post.
const MOST: i64 = 10;

pub async fn remember(
    conn: &mut PgConnection,
    listing: i64,
    hashes: &[Vec<u8>],
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO market_media (listing_id, hash)
         SELECT $1, hash FROM unnest($2::bytea[]) AS hash
         ON CONFLICT DO NOTHING",
        listing,
        hashes
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn reused(
    conn: &mut PgConnection,
    listing: &Listing,
    hashes: &[Vec<u8>],
) -> sqlx::Result<Vec<(Vec<u8>, Listing)>> {
    let rows = sqlx::query!(
        "SELECT DISTINCT ON (m.hash, l.owner_id) m.hash, l.id
         FROM market_media m
         JOIN market_listings l ON l.id = m.listing_id
         WHERE m.hash = ANY($1) AND l.guild_id = $2 AND l.slot = $3
             AND l.owner_id <> $4
         ORDER BY m.hash, l.owner_id, l.id DESC
         LIMIT $5",
        hashes,
        listing.guild,
        listing.slot.as_str(),
        listing.owner,
        MOST
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut found = Vec::new();
    for row in rows {
        if let Some(post) = get(&mut *conn, row.id).await? {
            found.push((row.hash, post));
        }
    }
    Ok(found)
}
