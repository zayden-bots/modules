use jiff::SignedDuration;
use sqlx::{PgConnection, PgExecutor};
use zayden_app::applications::Slot;
use zayden_app::drafts::{self, DraftRef};
use zayden_app::parents::ensure_guild;
use zayden_app::reputation::Member;
use zayden_app::restrictions::{self, Action};

use super::prices::tell_at;
use super::{renew, stored};
use crate::countries::{self, Country};
use crate::error::Problem;
use crate::fields::{Checked, Details, Kind, Payer, Terms};
use crate::tasks::{queue_price, queue_sync};

/// How long a buyer can open a payment dispute.
const KEEP: SignedDuration = SignedDuration::from_hours(180 * 24);
/// A post that takes longer to appear was cut off.
pub const STUCK: SignedDuration = SignedDuration::from_mins(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Not on Discord yet.
    Posting,
    Open,
    /// Everything is promised to someone who hasn't confirmed yet.
    Pending,
    Closed,
}

impl Status {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Posting => "posting",
            Self::Open => "open",
            Self::Pending => "pending",
            Self::Closed => "closed",
        }
    }

    fn parse(key: &str) -> Option<Self> {
        [Self::Posting, Self::Open, Self::Pending, Self::Closed]
            .into_iter()
            .find(|status| status.as_str() == key)
    }

    #[must_use]
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Open | Self::Pending)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Finished,
    Withdrawn,
    Moderator,
    /// The owner left the server.
    Left,
    Deleted,
    Expired,
}

impl CloseReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Withdrawn => "withdrawn",
            Self::Moderator => "moderator",
            Self::Left => "left",
            Self::Deleted => "deleted",
            Self::Expired => "expired",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub id: i64,
    pub guild: i64,
    pub slot: Slot,
    /// The bot that posted it, and the only one that can edit the message.
    pub application: i64,
    pub owner: i64,
    pub kind: Kind,
    pub status: Status,
    pub thread: Option<i64>,
    pub item: String,
    pub condition: String,
    pub price: String,
    pub country: &'static Country,
    pub ships_to: Option<String>,
    /// `None` on a Buy post.
    pub terms: Option<Terms>,
}

impl Listing {
    #[must_use]
    pub const fn member(&self) -> Member {
        Member { guild: self.guild, slot: self.slot, user: self.owner }
    }

    #[must_use]
    pub fn details(&self) -> Details {
        Details {
            item: self.item.clone(),
            condition: self.condition.clone(),
            price: self.price.clone(),
            country: self.country.name.to_owned(),
            ships_to: self.ships_to.clone().unwrap_or_default(),
        }
    }
}

struct Row {
    id: i64,
    guild_id: i64,
    slot: String,
    application_id: i64,
    owner_id: i64,
    kind: String,
    status: String,
    thread_id: Option<i64>,
    item: String,
    condition: String,
    price: String,
    country: String,
    ships_to: Option<String>,
    shipping_payer: Option<String>,
    local_pickup: bool,
    has_drives: bool,
}

impl TryFrom<Row> for Listing {
    type Error = sqlx::Error;

    fn try_from(row: Row) -> sqlx::Result<Self> {
        let terms = match row.shipping_payer {
            Some(payer) => Some(Terms {
                payer: stored(Payer::parse(&payer), "shipping_payer")?,
                local_pickup: row.local_pickup,
                has_drives: row.has_drives,
            }),
            None => None,
        };
        Ok(Self {
            id: row.id,
            guild: row.guild_id,
            slot: stored(row.slot.parse::<Slot>().ok(), "slot")?,
            application: row.application_id,
            owner: row.owner_id,
            kind: stored(Kind::parse(&row.kind), "kind")?,
            status: stored(Status::parse(&row.status), "status")?,
            thread: row.thread_id,
            item: row.item,
            condition: row.condition,
            price: row.price,
            country: stored(countries::by_code(&row.country), "country")?,
            ships_to: row.ships_to,
            terms,
        })
    }
}

pub async fn get(
    executor: impl PgExecutor<'_>,
    id: i64,
) -> sqlx::Result<Option<Listing>> {
    let row = sqlx::query_as!(
        Row,
        "SELECT id, guild_id, slot, application_id, owner_id, kind, status, thread_id,
                item, condition, price, country, ships_to, shipping_payer,
                local_pickup, has_drives
         FROM market_listings WHERE id = $1",
        id
    )
    .fetch_optional(executor)
    .await?;
    row.map(Listing::try_from).transpose()
}

pub async fn by_thread(
    executor: impl PgExecutor<'_>,
    thread: i64,
) -> sqlx::Result<Option<Listing>> {
    let row = sqlx::query_as!(
        Row,
        "SELECT id, guild_id, slot, application_id, owner_id, kind, status, thread_id,
                item, condition, price, country, ships_to, shipping_payer,
                local_pickup, has_drives
         FROM market_listings WHERE thread_id = $1",
        thread
    )
    .fetch_optional(executor)
    .await?;
    row.map(Listing::try_from).transpose()
}

pub(super) async fn lock(
    conn: &mut PgConnection,
    id: i64,
) -> sqlx::Result<Option<Listing>> {
    let locked = sqlx::query_scalar!(
        "SELECT id FROM market_listings WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    match locked {
        Some(id) => get(conn, id).await,
        None => Ok(None),
    }
}

pub async fn live_of(
    executor: impl PgExecutor<'_>,
    owner: Member,
    limit: i64,
) -> sqlx::Result<Vec<Listing>> {
    let rows = sqlx::query_as!(
        Row,
        "SELECT id, guild_id, slot, application_id, owner_id, kind, status, thread_id,
                item, condition, price, country, ships_to, shipping_payer,
                local_pickup, has_drives
         FROM market_listings
         WHERE guild_id = $1 AND slot = $2 AND owner_id = $3
             AND status IN ('open', 'pending')
         ORDER BY created_at DESC, id DESC
         LIMIT $4",
        owner.guild,
        owner.slot.as_str(),
        owner.user,
        limit
    )
    .fetch_all(executor)
    .await?;
    rows.into_iter().map(Listing::try_from).collect()
}

pub async fn forum(
    executor: impl PgExecutor<'_>,
    guild: i64,
) -> sqlx::Result<Option<i64>> {
    let forum = sqlx::query_scalar!(
        "SELECT forum_id FROM market_settings WHERE guild_id = $1",
        guild
    )
    .fetch_optional(executor)
    .await?;
    Ok(forum.flatten())
}

pub async fn threads(
    executor: impl PgExecutor<'_>,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        r#"SELECT thread_id AS "thread_id!" FROM market_listings
           WHERE guild_id = $1 AND slot = $2 AND thread_id IS NOT NULL
           UNION
           SELECT panel_thread_id FROM market_settings
           WHERE guild_id = $1 AND panel_thread_id IS NOT NULL"#,
        guild,
        slot.as_str()
    )
    .fetch_all(executor)
    .await
}

pub async fn posts_today(
    executor: impl PgExecutor<'_>,
    owner: Member,
) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "posts!" FROM market_listings
           WHERE guild_id = $1 AND slot = $2 AND owner_id = $3
               AND created_at > now() - interval '24 hours'"#,
        owner.guild,
        owner.slot.as_str(),
        owner.user
    )
    .fetch_one(executor)
    .await
}

#[derive(Debug, Clone, Copy)]
pub struct Submit {
    pub owner: Member,
    pub application: i64,
    pub kind: Kind,
    /// `None` on a Buy post.
    pub terms: Option<Terms>,
    pub daily_posts: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub enum Begun {
    Posting(Box<Listing>),
    /// Posted by an earlier submit, or expired.
    NoDraft,
    DailyLimit,
    Restricted,
    Invalid(Problem),
}

#[must_use]
pub const fn draft(owner: Member, kind: Kind) -> DraftRef<'static> {
    edit_draft(owner, kind.form())
}

#[must_use]
pub fn edit_form(listing: i64) -> String {
    format!("market.edit:{listing}")
}

#[must_use]
pub const fn edit_draft(owner: Member, form: &str) -> DraftRef<'_> {
    DraftRef { slot: owner.slot, guild: owner.guild, user: owner.user, form }
}

pub async fn begin(conn: &mut PgConnection, submit: &Submit) -> sqlx::Result<Begun> {
    let Submit { owner, application, kind, terms, daily_posts } = *submit;
    // Two submits of one member would both see room for another post.
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended(
             'market:' || $1::bigint::text || ':' || $2::text || ':'
                 || $3::bigint::text, 0))",
        owner.guild,
        owner.slot.as_str(),
        owner.user
    )
    .execute(&mut *conn)
    .await?;

    if restrictions::is_restricted(
        &mut *conn,
        owner.guild,
        owner.user,
        Action::Trade,
    )
    .await?
    {
        return Ok(Begun::Restricted);
    }
    // The draft comes first: a second press should hear that the first one worked.
    let fields = drafts::take(&mut *conn, draft(owner, kind)).await?;
    let Some(details) =
        fields.and_then(|fields| serde_json::from_value::<Details>(fields).ok())
    else {
        return Ok(Begun::NoDraft);
    };
    if posts_today(&mut *conn, owner).await? >= i64::from(daily_posts) {
        return Ok(Begun::DailyLimit);
    }
    let checked = match details.check(kind) {
        Ok(checked) => checked,
        Err(problem) => return Ok(Begun::Invalid(problem)),
    };

    ensure_guild(&mut *conn, owner.guild).await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO market_listings
             (slot, guild_id, application_id, owner_id, kind, item, condition, price,
              country, ships_to, shipping_payer, local_pickup, has_drives)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
         RETURNING id",
        owner.slot.as_str(),
        owner.guild,
        application,
        owner.user,
        kind.as_str(),
        checked.item,
        checked.condition,
        checked.price,
        checked.country.code.as_str(),
        checked.ships_to,
        terms.map(|terms| terms.payer.as_str()),
        terms.is_some_and(|terms| terms.local_pickup),
        terms.is_some_and(|terms| terms.has_drives)
    )
    .fetch_one(&mut *conn)
    .await?;
    let listing = get(conn, id).await?.ok_or(sqlx::Error::RowNotFound)?;
    Ok(Begun::Posting(Box::new(listing)))
}

pub async fn opened(
    executor: impl PgExecutor<'_>,
    id: i64,
    thread: i64,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        // A forum post has the id of its first message.
        "UPDATE market_listings
         SET status = 'open', thread_id = $2, screened_to = $2
         WHERE id = $1 AND status = 'posting'",
        id,
        thread
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn abandon(
    conn: &mut PgConnection,
    id: i64,
) -> sqlx::Result<Option<Listing>> {
    let Some(listing) = lock(&mut *conn, id).await? else {
        return Ok(None);
    };
    if listing.thread.is_some() {
        return Ok(None);
    }
    sqlx::query!("DELETE FROM market_listings WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;

    if listing.status == Status::Posting {
        let fields = serde_json::to_value(listing.details())
            .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let draft = draft(listing.member(), listing.kind);
        drafts::restore(conn, draft, &fields).await?;
    }
    Ok(Some(listing))
}

pub async fn stuck(
    executor: impl PgExecutor<'_>,
    application: i64,
) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT id FROM market_listings
         WHERE thread_id IS NULL AND created_at < now() - make_interval(secs => $1)
             AND (application_id = $2 OR created_at < now() - interval '1 day')
         ORDER BY id",
        STUCK.as_secs_f64(),
        application
    )
    .fetch_all(executor)
    .await
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub enum Edited {
    /// The post before and after.
    Done(Box<(Listing, Listing)>),
    NotOpen,
    /// The post has no file about them.
    DrivesAdded,
}

pub async fn edit(
    conn: &mut PgConnection,
    id: i64,
    new: &Checked,
    terms: Option<Terms>,
) -> sqlx::Result<Edited> {
    let Some(old) = lock(&mut *conn, id).await? else {
        return Ok(Edited::NotOpen);
    };
    if old.status != Status::Open {
        return Ok(Edited::NotOpen);
    }
    let has_drives =
        |terms: Option<Terms>| terms.is_some_and(|terms| terms.has_drives);
    if has_drives(terms) && !has_drives(old.terms) {
        return Ok(Edited::DrivesAdded);
    }
    let (item, country) = if old.kind == Kind::Buy {
        (new.item.as_str(), new.country)
    } else {
        (old.item.as_str(), old.country)
    };

    sqlx::query!(
        "UPDATE market_listings
         SET item = $2, condition = $3, price = $4, country = $5, ships_to = $6,
             shipping_payer = $7, local_pickup = $8, has_drives = $9
         WHERE id = $1",
        id,
        item,
        new.condition,
        new.price,
        country.code,
        new.ships_to,
        terms.map(|terms| terms.payer.as_str()),
        terms.is_some_and(|terms| terms.local_pickup),
        terms.is_some_and(|terms| terms.has_drives)
    )
    .execute(&mut *conn)
    .await?;
    let now = Listing {
        item: item.to_owned(),
        condition: new.condition.clone(),
        price: new.price.clone(),
        country,
        ships_to: new.ships_to.clone(),
        terms,
        ..old.clone()
    };
    renew(&mut *conn, id).await?;
    if now.kind == Kind::Sell && now.price != old.price {
        let at = tell_at(&mut *conn, id).await?;
        queue_price(&mut *conn, &now, at).await?;
    }
    queue_sync(conn, &now).await?;
    Ok(Edited::Done(Box::new((old, now))))
}

pub async fn close(
    conn: &mut PgConnection,
    id: i64,
    reason: CloseReason,
) -> sqlx::Result<Option<Listing>> {
    let Some(listing) = lock(&mut *conn, id).await? else {
        return Ok(None);
    };
    if listing.status == Status::Closed {
        return Ok(None);
    }
    sqlx::query!(
        "UPDATE market_listings
         SET status = 'closed', closed_at = now(), close_reason = $2
         WHERE id = $1",
        id,
        reason.as_str()
    )
    .execute(&mut *conn)
    .await?;
    let listing = Listing { status: Status::Closed, ..listing };
    queue_sync(conn, &listing).await?;
    Ok(Some(listing))
}

pub async fn close_all(
    conn: &mut PgConnection,
    owner: Member,
    reason: CloseReason,
) -> sqlx::Result<Vec<Listing>> {
    let ids = sqlx::query_scalar!(
        "SELECT id FROM market_listings
         WHERE guild_id = $1 AND slot = $2 AND owner_id = $3 AND status <> 'closed'
         ORDER BY id",
        owner.guild,
        owner.slot.as_str(),
        owner.user
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut closed = Vec::new();
    for id in ids {
        closed.extend(close(&mut *conn, id, reason).await?);
    }
    Ok(closed)
}

pub async fn purge(executor: impl PgExecutor<'_>) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        "DELETE FROM market_listings
         WHERE status = 'closed' AND closed_at < now() - make_interval(secs => $1)",
        KEEP.as_secs_f64()
    )
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}
