use marketplace::Problem;
use marketplace::fields::{Checked, Details, Kind, Payer, Terms};
use marketplace::history::{BOUGHT, SOLD, SWAPPED, TOPICS};
use marketplace::store::{
    self,
    Answer,
    Begun,
    CloseReason,
    Edited,
    Interest,
    Listing,
    Named,
    Settled,
    Side,
    Status,
    Submit,
    Trade,
    TradeStatus,
    VoidOrder,
    Voided,
};
use marketplace::tasks::{MAX_RETRIES, SyncPayload, retry_sync};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::drafts::{self, DraftRef};
use zayden_app::reputation::{self, Member};
use zayden_app::restrictions::{self, Action, NewRestriction};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const GUILD: i64 = 1;
const APP: i64 = 300;
const OWNER: i64 = 7;
const ANN: i64 = 8;
const BEN: i64 = 9;
const MODERATOR: i64 = 10;
const SLOT: Slot = Slot::Zayden;
const TERMS: Terms =
    Terms { payer: Payer::Buyer, local_pickup: false, has_drives: true };
const NO_IDS: [i64; 0] = [];
const NO_TOPICS: [(String, i64); 0] = [];

const fn member(user: i64) -> Member {
    Member { guild: GUILD, slot: SLOT, user }
}

const fn draft(user: i64, kind: Kind) -> DraftRef<'static> {
    DraftRef { slot: SLOT, guild: GUILD, user, form: kind.form() }
}

fn details() -> Details {
    Details {
        item: "RTX 3090".to_owned(),
        condition: "Good".to_owned(),
        price: "600 EUR".to_owned(),
        country: "Germany".to_owned(),
        ships_to: "EU".to_owned(),
    }
}

fn submit(kind: Kind, daily_posts: i16) -> Submit {
    Submit {
        owner: member(OWNER),
        application: APP,
        kind,
        terms: (kind != Kind::Buy).then_some(TERMS),
        daily_posts,
    }
}

async fn type_in(pool: &PgPool, kind: Kind, details: &Details) -> TestResult {
    let mut conn = pool.acquire().await?;
    let fields = serde_json::to_value(details)?;
    drafts::save(&mut conn, draft(OWNER, kind), &fields).await?;
    Ok(())
}

/// Commits a new post only, as the handler does.
async fn begin(pool: &PgPool, submit: &Submit) -> TestResult<Begun> {
    let mut tx = pool.begin().await?;
    let begun = store::begin(&mut tx, submit).await?;
    if matches!(begun, Begun::Posting(_)) {
        tx.commit().await?;
    }
    Ok(begun)
}

async fn posting(pool: &PgPool, kind: Kind) -> TestResult<Listing> {
    type_in(pool, kind, &details()).await?;
    let begun = begin(pool, &submit(kind, 20)).await?;
    let Begun::Posting(listing) = begun else {
        return Err(format!("{begun:?}").into());
    };
    Ok(*listing)
}

/// An open post that Ann and Ben are interested in.
async fn open(pool: &PgPool, kind: Kind) -> TestResult<i64> {
    let id = posting(pool, kind).await?.id;
    assert!(store::opened(pool, id, 1000 + id).await?);
    let mut conn = pool.acquire().await?;
    for user in [ANN, BEN] {
        assert_eq!(store::interest(&mut conn, id, user).await?, Interest::New);
    }
    Ok(id)
}

async fn name(
    conn: &mut PgConnection,
    listing: i64,
    partner: i64,
    everything: bool,
) -> TestResult<Trade> {
    let named = store::name_partner(conn, listing, partner, everything).await?;
    let Named::Asked(trade) = named else {
        return Err(format!("{named:?}").into());
    };
    Ok(trade)
}

/// Ann says that she traded with the owner.
async fn claim(conn: &mut PgConnection, listing: i64) -> TestResult<Trade> {
    let named = store::claim(conn, listing, ANN).await?;
    let Named::Asked(trade) = named else {
        return Err(format!("{named:?}").into());
    };
    Ok(trade)
}

async fn status(pool: &PgPool, listing: i64) -> TestResult<Status> {
    Ok(store::get(pool, listing).await?.ok_or("no listing")?.status)
}

async fn topics(pool: &PgPool, user: i64) -> TestResult<Vec<(String, i64)>> {
    let summary = reputation::summary(pool, member(user), &TOPICS).await?;
    Ok(summary.topics.into_iter().collect())
}

async fn block(pool: &PgPool, user: i64) -> TestResult {
    let mut conn = pool.acquire().await?;
    let restriction = NewRestriction {
        guild: GUILD,
        user,
        action: Action::Trade,
        by: MODERATOR,
        reason: None,
        until: None,
    };
    restrictions::restrict(&mut conn, &restriction).await?;
    Ok(())
}

async fn serve(pool: &PgPool) -> TestResult {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
         VALUES ($1, 'zayden', 'default', $1, 'z')",
        APP
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn queued(pool: &PgPool) -> TestResult<Vec<(String, String)>> {
    let rows =
        sqlx::query!("SELECT kind, key FROM scheduled_tasks ORDER BY kind, key")
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().map(|row| (row.kind, row.key)).collect())
}

const fn order(trade: i64) -> VoidOrder<'static> {
    VoidOrder { guild: GUILD, slot: SLOT, trade, by: MODERATOR, reason: "ring" }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_draft_becomes_a_post(pool: PgPool) {
    let listing = posting(&pool, Kind::Sell).await.unwrap();

    assert_eq!(listing.status, Status::Posting);
    assert_eq!(listing.country.code, "DE");
    assert_eq!(listing.terms, Some(TERMS));
    assert_eq!(listing.details(), details());
    assert!(store::opened(&pool, listing.id, 50).await.unwrap());
    assert!(!store::opened(&pool, listing.id, 51).await.unwrap());

    let found = store::by_thread(&pool, 50).await.unwrap().unwrap();
    assert_eq!((found.id, found.status), (listing.id, Status::Open));
    assert_eq!(store::threads(&pool, GUILD, SLOT).await.unwrap(), [50]);
    assert_eq!(store::threads(&pool, GUILD, Slot::Maria).await.unwrap(), NO_IDS);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_submits_post_a_draft_once(pool: PgPool) {
    type_in(&pool, Kind::Sell, &details()).await.unwrap();
    let submit = submit(Kind::Sell, 20);

    let (first, second) = tokio::join!(begin(&pool, &submit), begin(&pool, &submit));

    let results = [first.unwrap(), second.unwrap()];
    assert!(results.iter().any(|begun| matches!(begun, Begun::Posting(_))));
    assert!(results.contains(&Begun::NoDraft), "{results:?}");
    assert_eq!(store::posts_today(&pool, member(OWNER)).await.unwrap(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_submits_cannot_pass_the_daily_limit(pool: PgPool) {
    type_in(&pool, Kind::Sell, &details()).await.unwrap();
    type_in(&pool, Kind::Buy, &details()).await.unwrap();
    let (sell, buy) = (submit(Kind::Sell, 1), submit(Kind::Buy, 1));

    let (first, second) = tokio::join!(begin(&pool, &sell), begin(&pool, &buy));

    let results = [first.unwrap(), second.unwrap()];
    assert!(results.contains(&Begun::DailyLimit), "{results:?}");
    assert_eq!(store::posts_today(&pool, member(OWNER)).await.unwrap(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn closed_posts_count_towards_the_limit(pool: PgPool) {
    let id = open(&pool, Kind::Buy).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    store::close(&mut conn, id, CloseReason::Withdrawn).await.unwrap();

    type_in(&pool, Kind::Buy, &details()).await.unwrap();
    let begun = begin(&pool, &submit(Kind::Buy, 1)).await.unwrap();

    assert_eq!(begun, Begun::DailyLimit);
    let kept = drafts::load(&pool, draft(OWNER, Kind::Buy)).await.unwrap();
    assert!(kept.is_some());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_draft_is_kept_per_kind(pool: PgPool) {
    let trade = Details { price: "A 4090".to_owned(), ..details() };
    type_in(&pool, Kind::Sell, &details()).await.unwrap();
    type_in(&pool, Kind::Trade, &trade).await.unwrap();

    let begun = begin(&pool, &submit(Kind::Trade, 20)).await.unwrap();

    assert!(matches!(begun, Begun::Posting(listing) if listing.price == "A 4090"));
    let left = drafts::load(&pool, draft(OWNER, Kind::Sell)).await.unwrap();
    assert_eq!(left, Some(serde_json::to_value(details()).unwrap()));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_draft_is_checked_again(pool: PgPool) {
    let bad = Details { price: "free".to_owned(), ..details() };
    type_in(&pool, Kind::Sell, &bad).await.unwrap();

    let begun = begin(&pool, &submit(Kind::Sell, 20)).await.unwrap();

    assert_eq!(begun, Begun::Invalid(Problem::NoPrice));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_that_failed_gives_the_draft_back(pool: PgPool) {
    let listing = posting(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    assert_eq!(store::stuck(&pool, APP).await.unwrap(), NO_IDS);
    sqlx::query!(
        "UPDATE market_listings SET created_at = now() - interval '11 minutes'"
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(store::stuck(&pool, APP).await.unwrap(), [listing.id]);

    let undone = store::abandon(&mut conn, listing.id).await.unwrap();
    assert_eq!(undone.map(|listing| listing.owner), Some(OWNER));
    assert!(store::abandon(&mut conn, listing.id).await.unwrap().is_none());
    assert!(!store::opened(&pool, listing.id, 50).await.unwrap());
    assert_eq!(store::posts_today(&pool, member(OWNER)).await.unwrap(), 0);
    let draft = drafts::load(&pool, draft(OWNER, Kind::Sell)).await.unwrap();
    assert_eq!(draft, Some(serde_json::to_value(details()).unwrap()));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_newer_draft_is_not_replaced(pool: PgPool) {
    let listing = posting(&pool, Kind::Sell).await.unwrap();
    let newer = Details { item: "RTX 4090".to_owned(), ..details() };
    type_in(&pool, Kind::Sell, &newer).await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    store::abandon(&mut conn, listing.id).await.unwrap();

    let draft = drafts::load(&pool, draft(OWNER, Kind::Sell)).await.unwrap();
    assert_eq!(draft, Some(serde_json::to_value(newer).unwrap()));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_open_post_is_not_abandoned(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    assert!(store::abandon(&mut conn, id).await.unwrap().is_none());
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn interest_is_recorded_once_and_not_for_the_owner(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    let again = store::interest(&mut conn, id, ANN).await.unwrap();
    let own = store::interest(&mut conn, id, OWNER).await.unwrap();
    store::close(&mut conn, id, CloseReason::Withdrawn).await.unwrap();
    let late = store::interest(&mut conn, id, MODERATOR).await.unwrap();
    let missing = store::interest(&mut conn, id + 1, ANN).await.unwrap();

    assert_eq!((again, own), (Interest::Already, Interest::Own));
    assert_eq!((late, missing), (Interest::Closed, Interest::Closed));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_edit_keeps_what_the_video_shows(pool: PgPool) {
    let new = |kind| -> Checked {
        let details = Details {
            item: "RTX 4090".to_owned(),
            price: "500 EUR".to_owned(),
            country: "France".to_owned(),
            ..details()
        };
        details.check(kind).unwrap()
    };
    let sell = open(&pool, Kind::Sell).await.unwrap();
    let buy = open(&pool, Kind::Buy).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    let edited = store::edit(&mut conn, sell, &new(Kind::Sell), Some(TERMS)).await;
    let Edited::Done(edited) = edited.unwrap() else {
        panic!("the post is open");
    };
    let (old, now) = *edited;
    assert_eq!((old.price.as_str(), now.price.as_str()), ("600 EUR", "500 EUR"));
    assert_eq!((now.item.as_str(), now.country.code.as_str()), ("RTX 3090", "DE"));
    assert_eq!(store::get(&pool, sell).await.unwrap(), Some(now));

    let edited = store::edit(&mut conn, buy, &new(Kind::Buy), None).await;
    let Edited::Done(edited) = edited.unwrap() else {
        panic!("the post is open");
    };
    let (_, now) = *edited;
    assert_eq!((now.item.as_str(), now.country.code.as_str()), ("RTX 4090", "FR"));
    assert_eq!(store::get(&pool, buy).await.unwrap(), Some(now));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn drives_cannot_be_added_later(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let new = details().check(Kind::Sell).unwrap();
    let without = Terms { has_drives: false, ..TERMS };

    let removed = store::edit(&mut conn, id, &new, Some(without)).await.unwrap();
    assert!(matches!(removed, Edited::Done(_)), "{removed:?}");
    let added = store::edit(&mut conn, id, &new, Some(TERMS)).await.unwrap();
    assert_eq!(added, Edited::DrivesAdded);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_pending_post_takes_no_edit_and_no_second_partner(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    name(&mut conn, id, ANN, true).await.unwrap();

    assert_eq!(status(&pool, id).await.unwrap(), Status::Pending);
    let second = store::name_partner(&mut conn, id, BEN, true).await.unwrap();
    assert_eq!(second, Named::NotOpen);
    let new = details().check(Kind::Sell).unwrap();
    let edited = store::edit(&mut conn, id, &new, Some(TERMS)).await.unwrap();
    assert_eq!(edited, Edited::NotOpen);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_presses_cannot_promise_everything_twice(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let press = async |partner| {
        let mut tx = pool.begin().await.unwrap();
        let named = store::name_partner(&mut tx, id, partner, true).await.unwrap();
        tx.commit().await.unwrap();
        named
    };

    let named: [Named; 2] = tokio::join!(press(ANN), press(BEN)).into();

    assert!(named.iter().any(|named| matches!(named, Named::Asked(_))));
    assert!(named.contains(&Named::NotOpen), "{named:?}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_someone_interested_can_be_named(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    for user in [MODERATOR, OWNER] {
        let named = store::name_partner(&mut conn, id, user, true).await.unwrap();
        assert_eq!(named, Named::NotInterested);
    }
    name(&mut conn, id, ANN, false).await.unwrap();
    let again = store::name_partner(&mut conn, id, ANN, true).await.unwrap();

    assert_eq!(again, Named::Already);
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
    name(&mut conn, id, BEN, false).await.unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_trade_settles_once(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, true).await.unwrap().id;

    let other = store::answer(&mut conn, trade, BEN, Answer::Confirm).await.unwrap();
    assert_eq!(other, Settled::NotAsked);

    let press = async |answer| {
        let mut tx = pool.begin().await.unwrap();
        let settled = store::answer(&mut tx, trade, ANN, answer).await.unwrap();
        tx.commit().await.unwrap();
        settled
    };
    let settled: [Settled; 2] =
        tokio::join!(press(Answer::Confirm), press(Answer::NotMe)).into();
    assert!(settled.iter().any(|settled| matches!(settled, Settled::Done(_))));
    assert!(settled.contains(&Settled::Already), "{settled:?}");

    let late = store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();
    assert_eq!(late, Settled::Already);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_confirmed_trade_counts_for_both_sides(pool: PgPool) {
    for (kind, owner, partner) in [
        (Kind::Sell, SOLD, BOUGHT),
        (Kind::Trade, SWAPPED, SWAPPED),
        (Kind::Buy, BOUGHT, SOLD),
    ] {
        let mut conn = pool.acquire().await.unwrap();
        let id = open(&pool, kind).await.unwrap();
        let trade = name(&mut conn, id, ANN, true).await.unwrap().id;
        let settled =
            store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();

        assert!(matches!(settled, Settled::Done(_)), "{settled:?}");
        assert_eq!(status(&pool, id).await.unwrap(), Status::Closed);
        assert_eq!(topics(&pool, OWNER).await.unwrap(), [(owner.to_owned(), 1)]);
        assert_eq!(topics(&pool, ANN).await.unwrap(), [(partner.to_owned(), 1)]);

        sqlx::query!("DELETE FROM reputation_records").execute(&pool).await.unwrap();
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn not_me_opens_the_post_again(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, true).await.unwrap().id;

    let settled = store::answer(&mut conn, trade, ANN, Answer::NotMe).await.unwrap();

    assert!(
        matches!(settled, Settled::Done(t) if t.status == TradeStatus::Declined)
    );
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
    assert_eq!(topics(&pool, OWNER).await.unwrap(), NO_TOPICS);
    name(&mut conn, id, ANN, true).await.unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_declined_share_is_offered_again(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let share = name(&mut conn, id, ANN, false).await.unwrap().id;
    let rest = name(&mut conn, id, BEN, true).await.unwrap().id;

    let _ = store::answer(&mut conn, share, ANN, Answer::NotMe).await.unwrap();
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
    let _ = store::answer(&mut conn, rest, BEN, Answer::Confirm).await.unwrap();
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_last_answer_closes_the_post(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let ann = name(&mut conn, id, ANN, false).await.unwrap().id;
    let ben = name(&mut conn, id, BEN, true).await.unwrap().id;

    let _ = store::answer(&mut conn, ben, BEN, Answer::Confirm).await.unwrap();
    assert_eq!(status(&pool, id).await.unwrap(), Status::Pending);
    let _ = store::answer(&mut conn, ann, ANN, Answer::Confirm).await.unwrap();
    assert_eq!(status(&pool, id).await.unwrap(), Status::Closed);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_trade_that_was_not_everything_leaves_the_post_open(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, false).await.unwrap().id;

    let _ = store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();

    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_trade_without_an_answer_is_reminded_once_and_lapses(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, true).await.unwrap().id;
    let in_days = async |days: i32| {
        sqlx::query!(
            "UPDATE market_trades SET confirm_by = now() + make_interval(days => $1)",
            days
        )
        .execute(&pool)
        .await
        .unwrap();
    };

    assert_eq!(store::remind(&mut conn).await.unwrap(), 0);
    in_days(6).await;
    assert_eq!(store::remind(&mut conn).await.unwrap(), 1);
    assert_eq!(store::remind(&mut conn).await.unwrap(), 0);
    let reminder = ("market.ask".to_owned(), format!("market:{trade}:reminder"));
    assert!(queued(&pool).await.unwrap().contains(&reminder));

    assert_eq!(store::overdue(&pool).await.unwrap(), NO_IDS);
    in_days(-1).await;
    assert_eq!(store::overdue(&pool).await.unwrap(), [trade]);
    let lapsed = store::lapse(&mut conn, trade).await.unwrap().unwrap();

    assert_eq!(lapsed.status, TradeStatus::Lapsed);
    assert!(store::lapse(&mut conn, trade).await.unwrap().is_none());
    assert_eq!(status(&pool, id).await.unwrap(), Status::Closed);
    assert_eq!(topics(&pool, OWNER).await.unwrap(), NO_TOPICS);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_waiting_trade_can_be_cancelled(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, true).await.unwrap().id;

    let elsewhere = VoidOrder { guild: GUILD + 1, ..order(trade) };
    assert_eq!(store::void(&mut conn, elsewhere).await.unwrap(), Voided::Nothing);
    let voided = store::void(&mut conn, order(trade)).await.unwrap();

    assert!(matches!(voided, Voided::Cancelled(t) if t.status == TradeStatus::Void));
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
    assert_eq!(store::void(&mut conn, order(trade)).await.unwrap(), Voided::Nothing);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_confirmed_trade_can_be_taken_back(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, true).await.unwrap().id;
    let _ = store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();

    let voided = store::void(&mut conn, order(trade)).await.unwrap();

    assert!(matches!(voided, Voided::Uncounted(Some(_))), "{voided:?}");
    assert_eq!(topics(&pool, OWNER).await.unwrap(), NO_TOPICS);
    assert_eq!(topics(&pool, ANN).await.unwrap(), NO_TOPICS);
    let trade = store::trade(&pool, trade).await.unwrap().unwrap();
    assert_eq!(trade.status, TradeStatus::Void);
    assert_eq!(status(&pool, id).await.unwrap(), Status::Closed);
    assert_eq!(
        store::void(&mut conn, order(trade.id)).await.unwrap(),
        Voided::Nothing
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn old_posts_go_and_their_records_stay(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, true).await.unwrap().id;
    let _ = store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();
    let closed_for = async |days: i32| {
        sqlx::query!(
            "UPDATE market_listings SET closed_at = now() - make_interval(days => $1)",
            days
        )
        .execute(&pool)
        .await
        .unwrap();
    };

    closed_for(179).await;
    assert_eq!(store::purge(&pool).await.unwrap(), 0);
    closed_for(181).await;
    assert_eq!(store::purge(&pool).await.unwrap(), 1);

    assert!(store::trade(&pool, trade).await.unwrap().is_none());
    assert_eq!(topics(&pool, OWNER).await.unwrap(), [(SOLD.to_owned(), 1)]);
    let voided = store::void(&mut conn, order(trade)).await.unwrap();
    assert_eq!(voided, Voided::Uncounted(None));
    assert_eq!(topics(&pool, OWNER).await.unwrap(), NO_TOPICS);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restricted_member_cannot_post_or_trade(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, false).await.unwrap().id;
    block(&pool, ANN).await.unwrap();

    let confirm =
        store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();
    assert_eq!(confirm, Settled::Restricted);
    block(&pool, BEN).await.unwrap();
    let named = store::name_partner(&mut conn, id, BEN, true).await.unwrap();
    assert_eq!(named, Named::Restricted);

    let interest = store::interest(&mut conn, id, BEN).await.unwrap();
    assert_eq!(interest, Interest::Restricted);

    block(&pool, OWNER).await.unwrap();
    type_in(&pool, Kind::Sell, &details()).await.unwrap();
    let begun = begin(&pool, &submit(Kind::Sell, 20)).await.unwrap();
    assert_eq!(begun, Begun::Restricted);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_block_ends_everything_the_member_has_open(pool: PgPool) {
    serve(&pool).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let first = open(&pool, Kind::Sell).await.unwrap();
    let second = open(&pool, Kind::Buy).await.unwrap();
    let done = name(&mut conn, first, BEN, false).await.unwrap().id;
    let _ = store::answer(&mut conn, done, BEN, Answer::Confirm).await.unwrap();
    let waiting = name(&mut conn, first, ANN, true).await.unwrap().id;

    assert_eq!(store::restricted(&pool).await.unwrap(), []);
    block(&pool, ANN).await.unwrap();
    assert_eq!(store::restricted(&pool).await.unwrap(), [member(ANN)]);
    let partner = store::enforce(&mut conn, member(ANN)).await.unwrap();

    assert_eq!(partner.closed, []);
    assert_eq!(partner.voided.iter().map(|t| t.id).collect::<Vec<_>>(), [waiting]);
    assert_eq!(status(&pool, first).await.unwrap(), Status::Open);
    assert_eq!(store::restricted(&pool).await.unwrap(), []);

    block(&pool, OWNER).await.unwrap();
    assert_eq!(store::restricted(&pool).await.unwrap(), [member(OWNER)]);
    let owner = store::enforce(&mut conn, member(OWNER)).await.unwrap();

    let closed: Vec<i64> = owner.closed.iter().map(|listing| listing.id).collect();
    assert_eq!(closed, [first, second]);
    assert_eq!(store::restricted(&pool).await.unwrap(), []);
    assert_eq!(topics(&pool, OWNER).await.unwrap(), [(SOLD.to_owned(), 1)]);
    let keys = queued(&pool).await.unwrap();
    for id in [first, second] {
        let sync = ("market.sync".to_owned(), format!("market:{id}"));
        assert!(keys.contains(&sync), "{keys:?}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_who_left_can_still_get_an_answer(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, true).await.unwrap().id;

    let closed =
        store::close_all(&mut conn, member(OWNER), CloseReason::Left).await.unwrap();
    assert_eq!(closed.len(), 1);
    let settled =
        store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();

    assert!(matches!(settled, Settled::Done(_)), "{settled:?}");
    assert_eq!(status(&pool, id).await.unwrap(), Status::Closed);
    assert_eq!(topics(&pool, ANN).await.unwrap(), [(BOUGHT.to_owned(), 1)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_closed_post_is_synced_again_when_its_last_trade_settles(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, false).await.unwrap().id;
    let reason = CloseReason::Withdrawn;
    assert!(store::close(&mut conn, id, reason).await.unwrap().is_some());
    assert!(store::has_waiting(&pool, id).await.unwrap());
    sqlx::query!("DELETE FROM scheduled_tasks").execute(&pool).await.unwrap();

    let _ = store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();

    assert!(!store::has_waiting(&pool, id).await.unwrap());
    let sync = ("market.sync".to_owned(), format!("market:{id}"));
    assert_eq!(queued(&pool).await.unwrap(), [sync]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn my_posts_shows_what_is_open_and_what_waits(pool: PgPool) {
    let first = open(&pool, Kind::Sell).await.unwrap();
    let second = open(&pool, Kind::Buy).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, first, ANN, true).await.unwrap().id;
    let live = async || {
        let posts = store::live_of(&pool, member(OWNER), 25).await.unwrap();
        let mut ids: Vec<_> = posts.into_iter().map(|post| post.id).collect();
        ids.sort_unstable();
        ids
    };
    let waiting = async |user| {
        let trades = store::waiting_for(&pool, member(user), 25).await.unwrap();
        trades.into_iter().map(|trade| trade.id).collect::<Vec<_>>()
    };

    assert_eq!(live().await, [first, second]);
    assert_eq!(waiting(ANN).await, [trade]);
    assert_eq!(waiting(OWNER).await, NO_IDS);

    let _ = store::answer(&mut conn, trade, ANN, Answer::Confirm).await.unwrap();

    assert_eq!(live().await, [second]);
    assert_eq!(waiting(ANN).await, NO_IDS);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_panel_counts_as_a_thread_of_the_market(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    assert_eq!(store::forum(&pool, GUILD).await.unwrap(), None);
    sqlx::query!(
        "INSERT INTO market_settings (guild_id, forum_id, panel_thread_id)
         VALUES ($1, 60, 70)",
        GUILD
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut threads = store::threads(&pool, GUILD, SLOT).await.unwrap();
    threads.sort_unstable();

    assert_eq!(threads, [70, 1000 + id]);
    assert_eq!(store::forum(&pool, GUILD).await.unwrap(), Some(60));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn another_bot_waits_a_day_before_it_clears_a_post(pool: PgPool) {
    let id = posting(&pool, Kind::Sell).await.unwrap().id;
    let hours_ago = async |hours: i32| {
        sqlx::query!(
            "UPDATE market_listings
             SET created_at = now() - make_interval(hours => $1)",
            hours
        )
        .execute(&pool)
        .await
        .unwrap();
    };

    hours_ago(2).await;
    assert_eq!(store::stuck(&pool, APP + 1).await.unwrap(), NO_IDS);
    hours_ago(25).await;
    assert_eq!(store::stuck(&pool, APP + 1).await.unwrap(), [id]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_closed_before_it_was_up_is_cleared_without_its_draft(pool: PgPool) {
    let id = posting(&pool, Kind::Sell).await.unwrap().id;
    let mut conn = pool.acquire().await.unwrap();
    let closed =
        store::close_all(&mut conn, member(OWNER), CloseReason::Left).await.unwrap();
    assert_eq!(closed.len(), 1);
    assert_eq!(store::stuck(&pool, APP).await.unwrap(), NO_IDS);
    sqlx::query!(
        "UPDATE market_listings SET created_at = now() - interval '11 minutes'"
    )
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(store::stuck(&pool, APP).await.unwrap(), [id]);
    assert!(store::abandon(&mut conn, id).await.unwrap().is_some());

    assert!(store::get(&pool, id).await.unwrap().is_none());
    let left = drafts::load(&pool, draft(OWNER, Kind::Sell)).await.unwrap();
    assert_eq!(left, None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failed_sync_is_tried_for_a_day(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    serve(&pool).await.unwrap();
    let listing = store::get(&pool, id).await.unwrap().unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let mut waited = 0;
    let mut attempt = 0;

    while retry_sync(&mut conn, &listing, attempt, None).await.unwrap() {
        let task = sqlx::query!(
            r#"DELETE FROM scheduled_tasks WHERE kind = 'market.sync'
               RETURNING payload,
                   round(extract(epoch FROM run_at - now()) / 60)::int AS "minutes!""#
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let payload: SyncPayload = serde_json::from_value(task.payload).unwrap();
        assert_eq!(payload, SyncPayload { listing: id, attempt: attempt + 1 });
        waited += task.minutes;
        attempt = payload.attempt;
    }

    assert_eq!(attempt, MAX_RETRIES);
    assert!((23 * 60..=26 * 60).contains(&waited), "{waited}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_owner_confirms_what_a_partner_claims(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = claim(&mut conn, id).await.unwrap();

    assert_eq!((trade.owner, trade.partner), (OWNER, ANN));
    assert_eq!((trade.claimant(), trade.asked()), (ANN, OWNER));
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
    let ask = ("market.ask".to_owned(), format!("market:{}:ask", trade.id));
    assert!(queued(&pool).await.unwrap().contains(&ask));

    for answer in [Answer::Confirm, Answer::ConfirmAll, Answer::NotMe] {
        let own = store::answer(&mut conn, trade.id, ANN, answer).await.unwrap();
        assert_eq!(own, Settled::NotAsked);
    }
    assert_eq!(topics(&pool, ANN).await.unwrap(), NO_TOPICS);

    let settled =
        store::answer(&mut conn, trade.id, OWNER, Answer::Confirm).await.unwrap();
    assert!(matches!(settled, Settled::Done(_)), "{settled:?}");
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
    assert_eq!(topics(&pool, OWNER).await.unwrap(), [(SOLD.to_owned(), 1)]);
    assert_eq!(topics(&pool, ANN).await.unwrap(), [(BOUGHT.to_owned(), 1)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_claim_that_was_everything_closes_the_post(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let first = open(&pool, Kind::Sell).await.unwrap();
    let trade = claim(&mut conn, first).await.unwrap().id;
    let _ =
        store::answer(&mut conn, trade, OWNER, Answer::ConfirmAll).await.unwrap();
    assert_eq!(status(&pool, first).await.unwrap(), Status::Closed);

    let second = open(&pool, Kind::Sell).await.unwrap();
    let ben = name(&mut conn, second, BEN, false).await.unwrap().id;
    let ann = claim(&mut conn, second).await.unwrap().id;
    let _ = store::answer(&mut conn, ann, OWNER, Answer::ConfirmAll).await.unwrap();
    assert_eq!(status(&pool, second).await.unwrap(), Status::Pending);
    let _ = store::answer(&mut conn, ben, BEN, Answer::Confirm).await.unwrap();
    assert_eq!(status(&pool, second).await.unwrap(), Status::Closed);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_partner_cannot_say_that_it_was_everything(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = name(&mut conn, id, ANN, false).await.unwrap().id;

    let _ = store::answer(&mut conn, trade, ANN, Answer::ConfirmAll).await.unwrap();

    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_claim_that_is_turned_down_stays_down(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = claim(&mut conn, id).await.unwrap().id;

    let again = store::claim(&mut conn, id, ANN).await.unwrap();
    assert_eq!(again, Named::Already);
    let named = store::name_partner(&mut conn, id, ANN, true).await.unwrap();
    assert_eq!(named, Named::Already);
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);

    let _ = store::answer(&mut conn, trade, OWNER, Answer::NotMe).await.unwrap();
    assert_eq!(store::claim(&mut conn, id, ANN).await.unwrap(), Named::Refused);
    let named = name(&mut conn, id, ANN, true).await.unwrap();
    assert_eq!(named.named_by, Side::Owner);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_claim_that_falls_away_leaves_a_pending_post_alone(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let first = open(&pool, Kind::Sell).await.unwrap();
    let ann = claim(&mut conn, first).await.unwrap().id;
    let ben = name(&mut conn, first, BEN, true).await.unwrap().id;
    let _ = store::answer(&mut conn, ann, OWNER, Answer::NotMe).await.unwrap();
    assert_eq!(status(&pool, first).await.unwrap(), Status::Pending);
    let _ = store::answer(&mut conn, ben, BEN, Answer::NotMe).await.unwrap();
    assert_eq!(status(&pool, first).await.unwrap(), Status::Open);

    // Ben confirmed that everything is his, so only Ann's claim held the post.
    let second = open(&pool, Kind::Sell).await.unwrap();
    let ann = claim(&mut conn, second).await.unwrap().id;
    let ben = name(&mut conn, second, BEN, true).await.unwrap().id;
    let _ = store::answer(&mut conn, ben, BEN, Answer::Confirm).await.unwrap();
    assert_eq!(status(&pool, second).await.unwrap(), Status::Pending);
    let cancelled = store::void(&mut conn, order(ann)).await.unwrap();
    assert!(matches!(cancelled, Voided::Cancelled(_)), "{cancelled:?}");
    assert_eq!(status(&pool, second).await.unwrap(), Status::Closed);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_someone_interested_can_claim_an_open_post(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    for user in [MODERATOR, OWNER] {
        let named = store::claim(&mut conn, id, user).await.unwrap();
        assert_eq!(named, Named::NotInterested);
        assert!(!store::is_interested(&pool, id, user).await.unwrap());
    }
    assert!(store::is_interested(&pool, id, ANN).await.unwrap());

    block(&pool, ANN).await.unwrap();
    assert_eq!(store::claim(&mut conn, id, ANN).await.unwrap(), Named::Restricted);
    name(&mut conn, id, BEN, true).await.unwrap();
    assert_eq!(store::claim(&mut conn, id, ANN).await.unwrap(), Named::NotOpen);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_claim_waits_in_the_list_of_the_owner(pool: PgPool) {
    let id = open(&pool, Kind::Sell).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let trade = claim(&mut conn, id).await.unwrap().id;
    let waiting = async |user| {
        let trades = store::waiting_for(&pool, member(user), 25).await.unwrap();
        trades.into_iter().map(|trade| trade.id).collect::<Vec<_>>()
    };

    assert_eq!(waiting(OWNER).await, [trade]);
    assert_eq!(waiting(ANN).await, NO_IDS);
}
