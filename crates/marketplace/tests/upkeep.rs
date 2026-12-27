use jiff::{SignedDuration, Timestamp};
use marketplace::fields::{Details, Kind, Payer, Terms};
use marketplace::store::{
    self,
    Answer,
    Begun,
    Behind,
    CloseReason,
    Due,
    Edited,
    Interest,
    Named,
    Reachable,
    Renewal,
    Status,
    Submit,
};
use marketplace::sweep::upkeep;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::drafts;
use zayden_app::reputation::Member;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const GUILD: i64 = 1;
const APP: i64 = 300;
const OWNER: i64 = 7;
const ANN: i64 = 8;
const BEN: i64 = 9;
const SLOT: Slot = Slot::Zayden;
const TERMS: Terms =
    Terms { payer: Payer::Buyer, local_pickup: false, has_drives: false };

#[derive(Clone, Copy)]
struct Post {
    kind: Kind,
    owner: Member,
    price: &'static str,
}

const SELL: Post =
    Post { kind: Kind::Sell, owner: member(GUILD, OWNER), price: "600 EUR" };

const fn member(guild: i64, user: i64) -> Member {
    Member { guild, slot: SLOT, user }
}

const fn thread(listing: i64) -> i64 {
    1000 + listing
}

fn details(price: &str) -> Details {
    Details {
        item: "RTX 3090".to_owned(),
        condition: "Good".to_owned(),
        price: price.to_owned(),
        country: "Germany".to_owned(),
        ships_to: "EU".to_owned(),
    }
}

/// A post that isn't on Discord yet.
async fn posting(pool: &PgPool, post: Post) -> TestResult<i64> {
    let mut tx = pool.begin().await?;
    let fields = serde_json::to_value(details(post.price))?;
    drafts::save(&mut tx, store::draft(post.owner, post.kind), &fields).await?;
    let submit = Submit {
        owner: post.owner,
        application: APP,
        kind: post.kind,
        terms: (post.kind != Kind::Buy).then_some(TERMS),
        daily_posts: 20,
    };
    let begun = store::begin(&mut tx, &submit).await?;
    let Begun::Posting(listing) = begun else {
        return Err(format!("{begun:?}").into());
    };
    tx.commit().await?;
    Ok(listing.id)
}

async fn open(pool: &PgPool, post: Post) -> TestResult<i64> {
    let id = posting(pool, post).await?;
    store::opened(pool, id, thread(id)).await?;
    Ok(id)
}

async fn interested(pool: &PgPool, listing: i64, user: i64) -> TestResult {
    let mut conn = pool.acquire().await?;
    let interest = store::interest(&mut conn, listing, user).await?;
    if interest != Interest::New {
        return Err(format!("{interest:?}").into());
    }
    Ok(())
}

/// The id of the trade.
async fn name(
    pool: &PgPool,
    listing: i64,
    partner: i64,
    everything: bool,
) -> TestResult<i64> {
    let mut tx = pool.begin().await?;
    let named = store::name_partner(&mut tx, listing, partner, everything).await?;
    let Named::Asked(trade) = named else {
        return Err(format!("{named:?}").into());
    };
    tx.commit().await?;
    Ok(trade.id)
}

async fn answer(pool: &PgPool, trade: i64, user: i64, answer: Answer) -> TestResult {
    let mut tx = pool.begin().await?;
    let _ = store::answer(&mut tx, trade, user, answer).await?;
    tx.commit().await?;
    Ok(())
}

async fn close(pool: &PgPool, listing: i64) -> TestResult {
    let mut tx = pool.begin().await?;
    store::close(&mut tx, listing, CloseReason::Withdrawn).await?;
    tx.commit().await?;
    Ok(())
}

async fn edit(
    pool: &PgPool,
    listing: i64,
    kind: Kind,
    details: Details,
) -> TestResult {
    let new = details.check(kind)?;
    let terms = (kind != Kind::Buy).then_some(TERMS);
    let mut tx = pool.begin().await?;
    let edited = store::edit(&mut tx, listing, &new, terms).await?;
    if !matches!(edited, Edited::Done(_)) {
        return Err(format!("{edited:?}").into());
    }
    tx.commit().await?;
    Ok(())
}

async fn expire(pool: &PgPool, listing: i64) -> TestResult<Option<Status>> {
    let mut tx = pool.begin().await?;
    let closed = store::expire(&mut tx, listing).await?;
    tx.commit().await?;
    Ok(closed.map(|listing| listing.status))
}

async fn expires_in(pool: &PgPool, listing: i64, hours: i32) -> TestResult {
    sqlx::query!(
        "UPDATE market_listings SET expires_at = now() + make_interval(hours => $2)
         WHERE id = $1",
        listing,
        hours
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The days until the post ends, and whether the owner was asked.
async fn end(pool: &PgPool, listing: i64) -> TestResult<(f64, bool)> {
    let row = sqlx::query!(
        r#"SELECT (extract(epoch FROM expires_at - now()) / 86400)::float8 AS "days!",
                  asked_at IS NOT NULL AS "asked!"
           FROM market_listings WHERE id = $1"#,
        listing
    )
    .fetch_one(pool)
    .await?;
    Ok((row.days, row.asked))
}

/// The time by which the owner would have to answer.
async fn ask_until(pool: &PgPool, listing: i64) -> TestResult<Timestamp> {
    let renewal = store::renewal(pool, listing).await?;
    let Renewal::Ask(until) = renewal else {
        return Err(format!("{renewal:?}").into());
    };
    Ok(until)
}

async fn ask(pool: &PgPool, listing: i64) -> TestResult {
    let until = ask_until(pool, listing).await?;
    if !store::asked(pool, listing, until).await? {
        return Err("not marked as asked".into());
    }
    Ok(())
}

fn days_from_now(at: Timestamp) -> f64 {
    at.duration_since(Timestamp::now()).as_secs_f64() / 86400.0
}

fn days_ago(days: i64) -> TestResult<Timestamp> {
    let ago = SignedDuration::from_hours(days * 24);
    Ok(Timestamp::now().checked_sub(ago)?)
}

fn about(days: f64, expected: f64) -> bool {
    (days - expected).abs() <= 0.1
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

/// The keys of the queued tasks of a kind, and in how many minutes they run.
async fn queued(pool: &PgPool, kind: &str) -> TestResult<Vec<(String, f64)>> {
    let rows = sqlx::query!(
        r#"SELECT key,
                  (extract(epoch FROM run_at - now()) / 60)::float8 AS "minutes!"
           FROM scheduled_tasks WHERE kind = $1 ORDER BY key"#,
        kind
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.key, row.minutes)).collect())
}

async fn close_reason(pool: &PgPool, listing: i64) -> TestResult<Option<String>> {
    let reason = sqlx::query_scalar!(
        "SELECT close_reason FROM market_listings WHERE id = $1",
        listing
    )
    .fetch_one(pool)
    .await?;
    Ok(reason)
}

async fn status(pool: &PgPool, listing: i64) -> TestResult<Status> {
    Ok(store::get(pool, listing).await?.ok_or("no listing")?.status)
}

async fn screened_to(pool: &PgPool, listing: i64) -> TestResult<i64> {
    let posts = store::reachable(pool, GUILD, SLOT).await?;
    let post = posts.into_iter().find(|post| post.listing == listing);
    Ok(post.ok_or("not reachable")?.screened_to)
}

async fn behind(pool: &PgPool, listing: i64) -> TestResult<Vec<(i64, String)>> {
    let members = store::behind(pool, listing).await?;
    Ok(members.into_iter().map(|member| (member.user, member.price)).collect())
}

/// The ids of the posts that are named for a new one.
async fn reused(
    pool: &PgPool,
    listing: i64,
    hash: &[u8],
) -> TestResult<Vec<(Vec<u8>, i64)>> {
    let mut conn = pool.acquire().await?;
    let listing = store::get(&mut *conn, listing).await?.ok_or("no listing")?;
    let found = store::reused(&mut conn, &listing, &[hash.to_vec()]).await?;
    Ok(found.into_iter().map(|(hash, post)| (hash, post.id)).collect())
}

async fn remember(pool: &PgPool, listing: i64, hash: &[u8]) -> TestResult {
    let mut conn = pool.acquire().await?;
    store::remember(&mut conn, listing, &[hash.to_vec()]).await?;
    Ok(())
}

async fn hashes(pool: &PgPool) -> TestResult<i64> {
    let count = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM market_media"#)
        .fetch_one(pool)
        .await?;
    Ok(count)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_post_stays_for_30_days(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();

    let (days, asked) = end(&pool, id).await.unwrap();

    assert!(about(days, 30.0), "{days}");
    assert!(!asked);
    assert_eq!(store::due(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_owner_is_asked_three_days_before_the_end(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();

    expires_in(&pool, id, 4 * 24).await.unwrap();
    assert_eq!(store::due(&pool).await.unwrap(), []);
    assert_eq!(store::renewal(&pool, id).await.unwrap(), Renewal::NotDue);

    expires_in(&pool, id, 2 * 24).await.unwrap();
    let due = [Due { listing: id, guild: GUILD, slot: SLOT }];
    assert_eq!(store::due(&pool).await.unwrap(), due);
    let days = days_from_now(ask_until(&pool, id).await.unwrap());
    assert!(about(days, 3.0), "{days}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_unanswered_post_expires(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    let until = ask_until(&pool, id).await.unwrap();

    assert!(store::asked(&pool, id, until).await.unwrap());
    assert!(!store::asked(&pool, id, until).await.unwrap());
    assert_eq!(store::due(&pool).await.unwrap(), []);
    assert_eq!(store::renewal(&pool, id).await.unwrap(), Renewal::NotDue);
    assert_eq!(expire(&pool, id).await.unwrap(), None);

    expires_in(&pool, id, -1).await.unwrap();
    assert_eq!(store::due(&pool).await.unwrap().len(), 1);
    assert_eq!(store::renewal(&pool, id).await.unwrap(), Renewal::Expire);
    assert_eq!(expire(&pool, id).await.unwrap(), Some(Status::Closed));
    let reason = close_reason(&pool, id).await.unwrap();
    assert_eq!(reason.as_deref(), Some("expired"));
    assert_eq!(expire(&pool, id).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_past_its_end_is_asked_before_it_expires(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, -24).await.unwrap();

    let days = days_from_now(ask_until(&pool, id).await.unwrap());

    assert!(about(days, 3.0), "{days}");
    assert_eq!(expire(&pool, id).await.unwrap(), None);
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn renewing_gives_30_days_again(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    ask(&pool, id).await.unwrap();

    let until = store::renew(&pool, id).await.unwrap().unwrap();

    let days = days_from_now(until);
    assert!(about(days, 30.0), "{days}");
    let (days, asked) = end(&pool, id).await.unwrap();
    assert!(about(days, 30.0), "{days}");
    assert!(!asked);
    assert_eq!(expire(&pool, id).await.unwrap(), None);

    close(&pool, id).await.unwrap();
    assert_eq!(store::renew(&pool, id).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_owner_writing_keeps_a_post_up(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    ask(&pool, id).await.unwrap();

    store::wrote(&pool, thread(id), ANN, Timestamp::now()).await.unwrap();
    let (days, asked) = end(&pool, id).await.unwrap();
    assert!(about(days, 3.0), "{days}");
    assert!(asked);

    store::wrote(&pool, thread(id), OWNER, Timestamp::now()).await.unwrap();
    let (days, asked) = end(&pool, id).await.unwrap();
    assert!(about(days, 30.0), "{days}");
    assert!(!asked);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_old_message_never_brings_the_end_closer(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 20 * 24).await.unwrap();

    let at = days_ago(28).unwrap();
    store::wrote(&pool, thread(id), OWNER, at).await.unwrap();

    let (days, _) = end(&pool, id).await.unwrap();
    assert!(about(days, 20.0), "{days}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_stays_30_days_from_when_its_owner_wrote(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    ask(&pool, id).await.unwrap();
    expires_in(&pool, id, 24).await.unwrap();

    let at = days_ago(10).unwrap();
    store::wrote(&pool, thread(id), OWNER, at).await.unwrap();

    let (days, asked) = end(&pool, id).await.unwrap();
    assert!(about(days, 20.0), "{days}");
    assert!(!asked);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_message_between_the_question_and_the_mark_counts(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    let until = ask_until(&pool, id).await.unwrap();

    store::wrote(&pool, thread(id), OWNER, Timestamp::now()).await.unwrap();

    assert!(!store::asked(&pool, id, until).await.unwrap());
    let (days, asked) = end(&pool, id).await.unwrap();
    assert!(about(days, 30.0), "{days}");
    assert!(!asked);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_edit_counts_as_a_sign_of_the_owner(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    ask(&pool, id).await.unwrap();
    expires_in(&pool, id, 24).await.unwrap();

    edit(&pool, id, Kind::Sell, details("600 EUR")).await.unwrap();

    let (days, asked) = end(&pool, id).await.unwrap();
    assert!(about(days, 30.0), "{days}");
    assert!(!asked);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_pending_post_is_not_due_until_it_opens_again(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    interested(&pool, id, ANN).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    ask(&pool, id).await.unwrap();
    let trade = name(&pool, id, ANN, true).await.unwrap();
    expires_in(&pool, id, -24).await.unwrap();

    assert_eq!(store::due(&pool).await.unwrap(), []);
    assert_eq!(store::renewal(&pool, id).await.unwrap(), Renewal::NotDue);
    assert_eq!(expire(&pool, id).await.unwrap(), None);

    answer(&pool, trade, ANN, Answer::NotMe).await.unwrap();

    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
    ask_until(&pool, id).await.unwrap();
    assert_eq!(expire(&pool, id).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_that_was_never_put_up_is_not_due(pool: PgPool) {
    let id = posting(&pool, SELL).await.unwrap();
    expires_in(&pool, id, -24).await.unwrap();

    assert_eq!(store::due(&pool).await.unwrap(), []);
    assert_eq!(store::renewal(&pool, id).await.unwrap(), Renewal::NotDue);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_due_post_is_queued_for_renewal_once(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();

    upkeep(&pool).await;
    upkeep(&pool).await;

    let tasks = queued(&pool, "market.renew").await.unwrap();
    let keys: Vec<_> = tasks.into_iter().map(|(key, _)| key).collect();
    assert_eq!(keys, [format!("market:{id}")]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_waits_while_the_module_is_off(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = open(&pool, SELL).await.unwrap();
    expires_in(&pool, id, 2 * 24).await.unwrap();
    sqlx::query!(
        "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
         VALUES ($1, 'zayden', 'marketplace', FALSE)",
        GUILD
    )
    .execute(&pool)
    .await
    .unwrap();

    upkeep(&pool).await;

    assert_eq!(queued(&pool, "market.renew").await.unwrap(), []);
    let (days, asked) = end(&pool, id).await.unwrap();
    assert!(about(days, 7.0), "{days}");
    assert!(!asked);
    assert_eq!(status(&pool, id).await.unwrap(), Status::Open);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn posts_that_can_still_be_written_in_are_reachable(pool: PgPool) {
    let open_post = open(&pool, SELL).await.unwrap();
    let pending = open(&pool, SELL).await.unwrap();
    interested(&pool, pending, ANN).await.unwrap();
    name(&pool, pending, ANN, true).await.unwrap();
    let waiting = open(&pool, SELL).await.unwrap();
    interested(&pool, waiting, ANN).await.unwrap();
    name(&pool, waiting, ANN, false).await.unwrap();
    close(&pool, waiting).await.unwrap();
    let closed = open(&pool, SELL).await.unwrap();
    close(&pool, closed).await.unwrap();
    let elsewhere = Post { owner: member(GUILD + 1, OWNER), ..SELL };
    open(&pool, elsewhere).await.unwrap();
    posting(&pool, SELL).await.unwrap();

    let found = store::reachable(&pool, GUILD, SLOT).await.unwrap();

    let expected = [(open_post, true), (pending, true), (waiting, false)].map(
        |(listing, live)| Reachable {
            listing,
            thread: thread(listing),
            owner: OWNER,
            live,
            screened_to: thread(listing),
        },
    );
    assert_eq!(found, expected);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn screening_only_moves_forward(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    let start = thread(id);

    for (message, expected) in [(10, 10), (5, 10), (20, 20)] {
        store::screened(&pool, start, start + message).await.unwrap();
        let screened = screened_to(&pool, id).await.unwrap();
        assert_eq!(screened, start + expected, "{message}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_interested_are_behind_until_they_hear_of_a_new_price(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    interested(&pool, id, ANN).await.unwrap();
    interested(&pool, id, BEN).await.unwrap();
    assert_eq!(behind(&pool, id).await.unwrap(), []);

    edit(&pool, id, Kind::Sell, details("500 EUR")).await.unwrap();
    let old = "600 EUR".to_owned();
    let both = [(ANN, old.clone()), (BEN, old.clone())];
    assert_eq!(behind(&pool, id).await.unwrap(), both);

    let ann = Behind { user: ANN, price: old.clone() };
    assert!(store::heard(&pool, id, &ann, "500 EUR").await.unwrap());
    assert!(!store::heard(&pool, id, &ann, "500 EUR").await.unwrap());
    assert_eq!(behind(&pool, id).await.unwrap(), [(BEN, old)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_price_that_went_back_leaves_nobody_behind(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    interested(&pool, id, ANN).await.unwrap();

    edit(&pool, id, Kind::Sell, details("700 EUR")).await.unwrap();
    assert_eq!(behind(&pool, id).await.unwrap().len(), 1);
    edit(&pool, id, Kind::Sell, details("600 EUR")).await.unwrap();

    assert_eq!(behind(&pool, id).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn someone_with_a_deal_is_not_behind(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    interested(&pool, id, ANN).await.unwrap();
    interested(&pool, id, BEN).await.unwrap();
    let ann = name(&pool, id, ANN, false).await.unwrap();
    let ben = name(&pool, id, BEN, false).await.unwrap();
    edit(&pool, id, Kind::Sell, details("500 EUR")).await.unwrap();
    assert_eq!(behind(&pool, id).await.unwrap(), []);

    answer(&pool, ann, ANN, Answer::Confirm).await.unwrap();
    assert_eq!(behind(&pool, id).await.unwrap(), []);
    answer(&pool, ben, BEN, Answer::NotMe).await.unwrap();

    let only_ben = [(BEN, "600 EUR".to_owned())];
    assert_eq!(behind(&pool, id).await.unwrap(), only_ben);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_a_new_price_of_a_sale_is_announced(pool: PgPool) {
    serve(&pool).await.unwrap();
    let sell = open(&pool, SELL).await.unwrap();
    let buy = open(&pool, Post { kind: Kind::Buy, ..SELL }).await.unwrap();

    let worn = Details { condition: "Worn".to_owned(), ..details("600 EUR") };
    edit(&pool, sell, Kind::Sell, worn).await.unwrap();
    edit(&pool, buy, Kind::Buy, details("500 EUR")).await.unwrap();
    assert_eq!(queued(&pool, "market.price").await.unwrap(), []);

    edit(&pool, sell, Kind::Sell, details("500 EUR")).await.unwrap();

    let tasks = queued(&pool, "market.price").await.unwrap();
    let [(key, minutes)] = tasks.as_slice() else {
        panic!("{tasks:?}");
    };
    assert_eq!(*key, format!("market:{sell}"));
    assert!((9.0..=10.1).contains(minutes), "{minutes}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_price_is_announced_at_most_once_a_day(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = open(&pool, SELL).await.unwrap();
    edit(&pool, id, Kind::Sell, details("500 EUR")).await.unwrap();
    store::told(&pool, id).await.unwrap();
    // A task that still waits keeps its earlier time.
    sqlx::query!("DELETE FROM scheduled_tasks").execute(&pool).await.unwrap();

    edit(&pool, id, Kind::Sell, details("400 EUR")).await.unwrap();

    let tasks = queued(&pool, "market.price").await.unwrap();
    let [(_, minutes)] = tasks.as_slice() else {
        panic!("{tasks:?}");
    };
    let day = 24.0 * 60.0;
    assert!((day - 1.0..=day + 0.1).contains(minutes), "{minutes}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_file_is_found_again_on_another_members_post_of_the_server(pool: PgPool) {
    let anns = Post { owner: member(GUILD, ANN), ..SELL };
    let abroad = Post { owner: member(GUILD + 1, BEN), ..SELL };
    let hash = [1; 32];
    let other = open(&pool, anns).await.unwrap();
    let own = open(&pool, SELL).await.unwrap();
    let elsewhere = open(&pool, abroad).await.unwrap();
    let new = open(&pool, SELL).await.unwrap();
    for id in [other, own, elsewhere, new] {
        remember(&pool, id, &hash).await.unwrap();
    }

    let found = reused(&pool, new, &hash).await.unwrap();

    assert_eq!(found, [(hash.to_vec(), other)]);
    assert_eq!(reused(&pool, new, &[2; 32]).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_newest_post_of_a_member_is_named(pool: PgPool) {
    let anns = Post { owner: member(GUILD, ANN), ..SELL };
    let hash = [1; 32];
    let older = open(&pool, anns).await.unwrap();
    let newer = open(&pool, anns).await.unwrap();
    let new = open(&pool, SELL).await.unwrap();
    for id in [older, newer] {
        remember(&pool, id, &hash).await.unwrap();
    }

    let found = reused(&pool, new, &hash).await.unwrap();

    assert_eq!(found, [(hash.to_vec(), newer)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_hash_is_kept_once_and_goes_with_its_post(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();

    remember(&pool, id, &[1; 32]).await.unwrap();
    remember(&pool, id, &[1; 32]).await.unwrap();
    assert_eq!(hashes(&pool).await.unwrap(), 1);

    sqlx::query!("DELETE FROM market_listings WHERE id = $1", id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(hashes(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn purging_an_old_post_takes_its_hashes(pool: PgPool) {
    let id = open(&pool, SELL).await.unwrap();
    remember(&pool, id, &[1; 32]).await.unwrap();
    close(&pool, id).await.unwrap();
    sqlx::query!(
        "UPDATE market_listings SET closed_at = now() - interval '181 days'"
    )
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(store::purge(&pool).await.unwrap(), 1);

    assert_eq!(hashes(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn holding_posts_never_waits_for_one_in_use(pool: PgPool) {
    let [used, free] =
        [open(&pool, SELL).await.unwrap(), open(&pool, SELL).await.unwrap()];
    for id in [used, free] {
        expires_in(&pool, id, 1).await.unwrap();
    }
    sqlx::query!(
        "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
         VALUES ($1, 'zayden', 'marketplace', FALSE)",
        GUILD
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    store::renew(&mut *tx, used).await.unwrap();

    let held = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        store::hold_posts(&pool),
    )
    .await;

    assert_eq!(held.unwrap().unwrap(), 1);
}
