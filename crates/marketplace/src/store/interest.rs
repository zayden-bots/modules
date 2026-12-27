use sqlx::PgConnection;
use zayden_app::restrictions::{self, Action};

use super::listings::lock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Interest {
    New,
    Already,
    /// The owner of the post.
    Own,
    Closed,
    Restricted,
}

pub async fn interest(
    conn: &mut PgConnection,
    listing: i64,
    user: i64,
) -> sqlx::Result<Interest> {
    let Some(listing) = lock(&mut *conn, listing).await? else {
        return Ok(Interest::Closed);
    };
    if listing.owner == user {
        return Ok(Interest::Own);
    }
    if !listing.status.is_live() {
        return Ok(Interest::Closed);
    }
    if restrictions::is_restricted(&mut *conn, listing.guild, user, Action::Trade)
        .await?
    {
        return Ok(Interest::Restricted);
    }
    let result = sqlx::query!(
        "INSERT INTO market_interest (listing_id, user_id, price)
         SELECT id, $2, price FROM market_listings WHERE id = $1
         ON CONFLICT DO NOTHING",
        listing.id,
        user
    )
    .execute(conn)
    .await?;
    Ok(if result.rows_affected() == 1 { Interest::New } else { Interest::Already })
}
