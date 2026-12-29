mod caps;
mod fake;

use std::sync::Arc;

use fake::{Discord, Written};
use jiff::Timestamp;
use marketplace::bot::Bot;
use marketplace::fields::{Details, Kind, Payer, Terms};
use marketplace::state::MarketState;
use marketplace::store::{self, Begun, Edited, Renewal, Status, Submit};
use marketplace::tasks::PostPayload;
use marketplace::{catch_up, drops, renewal, screen, tags};
use serenity::all::{Guild, GuildId, Message};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::drafts;
use zayden_app::reputation::Member;
use zayden_app::restrictions::{self, Action, NewRestriction};
use zayden_app::state::AppState;
use zayden_core::Screen;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const OWNER: Member = Member { guild: 1, slot: Slot::Zayden, user: 7 };
const ANN: i64 = 8;
const BEN: i64 = 9;
const THREAD: i64 = 50;
const TERMS: Terms =
    Terms { payer: Payer::Buyer, local_pickup: false, has_drives: false };

struct World {
    pool: PgPool,
    app: Arc<AppState>,
    discord: Discord,
    state: MarketState,
    listing: i64,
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

/// The id of a message from that many days ago.
fn days_ago(days: i64, nth: i64) -> i64 {
    let then = Timestamp::now().as_millisecond() - days * 86_400_000;
    ((then - 1_420_070_400_000) << 22) + nth
}

impl World {
    /// A post that is open, whose owner is still there.
    async fn new(pool: PgPool) -> TestResult<Self> {
        sqlx::query!(
            "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
             VALUES (300, 'zayden', 'default', 300, 'z')"
        )
        .execute(&pool)
        .await?;
        let mut conn = pool.acquire().await?;
        let fields = serde_json::to_value(details("600 EUR"))?;
        drafts::save(&mut conn, store::draft(OWNER, Kind::Sell), &fields).await?;
        let submit = Submit {
            owner: OWNER,
            application: 300,
            kind: Kind::Sell,
            terms: Some(TERMS),
            daily_posts: 3,
        };
        let begun = store::begin(&mut conn, &submit).await?;
        let Begun::Posting(listing) = begun else {
            return Err(format!("{begun:?}").into());
        };
        store::opened(&mut *conn, listing.id, THREAD).await?;
        drop(conn);
        // The draft made the row of the server, which this needs.
        sqlx::query!(
            "INSERT INTO mod_log_channels (guild_id, source, channel_id)
             VALUES (1, 'all', 90)"
        )
        .execute(&pool)
        .await?;

        let discord = Discord::start().await;
        discord.has_member(OWNER.user);
        discord.has_thread(THREAD, Vec::new());
        Ok(Self {
            app: caps::app(&pool),
            pool,
            discord,
            state: MarketState::default(),
            listing: listing.id,
        })
    }

    async fn catch_up(&self) -> TestResult {
        let mut guild = Guild::default();
        guild.id = GuildId::new(1);
        let bot =
            Bot { http: &self.discord.http, app: &self.app, slot: Slot::Zayden };
        Ok(catch_up::run(&self.state, bot, &guild)
            .await
            .map_err(|error| error.to_string())?)
    }

    /// A message that comes in while the bot is running.
    async fn hear(&self, written: Written) -> TestResult {
        let mut message = fake::message(THREAD, written);
        let fields = message.as_object_mut().ok_or("not an object")?;
        fields.insert("guild_id".to_owned(), "1".into());
        let message: Message = serde_json::from_value(message)?;
        let bot =
            Bot { http: &self.discord.http, app: &self.app, slot: Slot::Zayden };
        let seen = screen::screen(&self.state, bot, &message)
            .await
            .map_err(|error| error.to_string())?;
        if seen != Screen::Consumed {
            return Err("not taken as a reply".into());
        }
        Ok(())
    }

    async fn renew(&self) -> TestResult {
        let post = PostPayload { listing: self.listing };
        let http = &self.discord.http;
        Ok(renewal::run(&self.state, http, &self.app, post)
            .await
            .map_err(|error| error.to_string())?)
    }

    async fn tell(&self) -> TestResult {
        let post = PostPayload { listing: self.listing };
        Ok(drops::run(&self.discord.http, &self.app, post)
            .await
            .map_err(|error| error.to_string())?)
    }

    async fn status(&self) -> TestResult<Status> {
        let listing = store::get(&self.pool, self.listing).await?;
        Ok(listing.ok_or("no listing")?.status)
    }

    async fn close_reason(&self) -> TestResult<Option<String>> {
        let reason = sqlx::query_scalar!(
            "SELECT close_reason FROM market_listings WHERE id = $1",
            self.listing
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(reason)
    }

    async fn ends_in(&self, hours: i32, asked: bool) -> TestResult {
        sqlx::query!(
            "UPDATE market_listings
             SET expires_at = now() + make_interval(hours => $1),
                 asked_at = CASE WHEN $2 THEN now() END",
            hours,
            asked
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn days_left(&self) -> TestResult<f64> {
        let days = sqlx::query_scalar!(
            r#"SELECT (extract(epoch FROM expires_at - now()) / 86400)::float8 AS "d!"
               FROM market_listings"#
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(days)
    }

    async fn screened_to(&self) -> TestResult<Option<i64>> {
        let id = sqlx::query_scalar!("SELECT screened_to FROM market_listings")
            .fetch_one(&self.pool)
            .await?;
        Ok(id)
    }

    async fn logged(&self) -> TestResult<Vec<String>> {
        let keys = sqlx::query_scalar!(
            "SELECT key FROM scheduled_tasks WHERE kind = 'platform.log'
             ORDER BY key"
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(keys)
    }

    async fn interested(&self, users: &[i64]) -> TestResult {
        let mut conn = self.pool.acquire().await?;
        for user in users {
            let _ = store::interest(&mut conn, self.listing, *user).await?;
        }
        Ok(())
    }

    async fn reprice(&self, price: &str) -> TestResult {
        let new = details(price).check(Kind::Sell)?;
        let mut conn = self.pool.acquire().await?;
        let edited = store::edit(&mut conn, self.listing, &new, Some(TERMS)).await?;
        if !matches!(edited, Edited::Done(_)) {
            return Err(format!("{edited:?}").into());
        }
        Ok(())
    }

    async fn queued(&self, kind: &str) -> TestResult<i64> {
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM scheduled_tasks WHERE kind = $1"#,
            kind
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(count)
    }

    fn page_requests(&self) -> usize {
        self.discord
            .requests()
            .iter()
            .filter(|request| request.line.contains("/messages?"))
            .count()
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn missed_replies_are_checked_once(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    let mut written: Vec<_> = (0..250)
        .map(|nth| Written { id: days_ago(2, nth), author: ANN, text: "hello" })
        .collect();
    let last = days_ago(1, 0);
    written.push(Written { id: last, author: ANN, text: "ann@example.com" });
    world.discord.has_thread(THREAD, written);

    world.catch_up().await.unwrap();

    assert_eq!(world.page_requests(), 3);
    assert_eq!(world.screened_to().await.unwrap(), Some(last));
    let flag = format!("1:marketplace:flag:{last}:0");
    assert_eq!(world.logged().await.unwrap(), [flag]);
    let days = world.days_left().await.unwrap();
    assert!((days - 30.0).abs() < 0.1, "{days}");

    world.catch_up().await.unwrap();
    assert_eq!(world.page_requests(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn nothing_is_read_while_the_module_is_off(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    sqlx::query!(
        "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
         VALUES (1, 'zayden', 'marketplace', FALSE)"
    )
    .execute(&world.pool)
    .await
    .unwrap();
    let reply = Written { id: days_ago(1, 0), author: ANN, text: "ann@example.com" };
    world.discord.has_thread(THREAD, vec![reply]);

    world.catch_up().await.unwrap();

    assert_eq!(world.page_requests(), 0);
    assert_eq!(world.logged().await.unwrap(), Vec::<String>::new());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_answer_during_downtime_keeps_the_post(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.ends_in(-1, true).await.unwrap();
    let answer = Written { id: days_ago(2, 0), author: OWNER.user, text: "yes" };
    world.discord.has_thread(THREAD, vec![answer]);

    world.renew().await.unwrap();
    assert_eq!(world.status().await.unwrap(), Status::Open);

    world.catch_up().await.unwrap();
    world.renew().await.unwrap();

    assert_eq!(world.status().await.unwrap(), Status::Open);
    let days = world.days_left().await.unwrap();
    assert!((days - 28.0).abs() < 0.1, "{days}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_stays_until_its_thread_can_be_read(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.ends_in(-1, true).await.unwrap();
    let answer = Written { id: days_ago(2, 0), author: OWNER.user, text: "yes" };
    world.discord.has_thread(THREAD, vec![answer]);
    world.discord.close_off(THREAD);

    world.catch_up().await.unwrap();
    assert!(world.renew().await.is_err());
    assert_eq!(world.status().await.unwrap(), Status::Open);

    world.discord.let_in(THREAD);
    world.renew().await.unwrap();
    assert_eq!(world.status().await.unwrap(), Status::Open);
    let days = world.days_left().await.unwrap();
    assert!((days - 28.0).abs() < 0.1, "{days}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_answer_the_bot_never_got_keeps_the_post(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.catch_up().await.unwrap();
    world.ends_in(-1, true).await.unwrap();
    let answer = Written { id: days_ago(1, 0), author: OWNER.user, text: "yes" };
    world.discord.has_thread(THREAD, vec![answer]);

    world.renew().await.unwrap();

    assert_eq!(world.status().await.unwrap(), Status::Open);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_very_long_thread_is_read_to_its_end(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    let mut written: Vec<_> = (0..1200)
        .map(|nth| Written { id: days_ago(2, nth), author: ANN, text: "hello" })
        .collect();
    let last = days_ago(1, 0);
    written.push(Written { id: last, author: ANN, text: "ann@example.com" });
    world.discord.has_thread(THREAD, written);

    world.catch_up().await.unwrap();

    assert_eq!(world.screened_to().await.unwrap(), Some(last));
    assert_eq!(world.logged().await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_live_reply_doesnt_hide_missed_ones(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    let missed =
        Written { id: days_ago(1, 0), author: ANN, text: "ann@example.com" };
    let live = Written { id: days_ago(0, 0), author: BEN, text: "hello" };
    world.discord.has_thread(THREAD, vec![missed, live]);
    world.discord.close_off(THREAD);
    world.catch_up().await.unwrap();

    world.hear(live).await.unwrap();
    assert_eq!(world.screened_to().await.unwrap(), Some(THREAD));

    world.discord.let_in(THREAD);
    world.catch_up().await.unwrap();
    assert_eq!(world.logged().await.unwrap().len(), 1);
    assert_eq!(world.screened_to().await.unwrap(), Some(live.id));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_live_reply_of_the_owner_is_saved_once_an_hour(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.catch_up().await.unwrap();
    world.ends_in(24, true).await.unwrap();
    let first = Written { id: days_ago(0, 0), author: OWNER.user, text: "yes" };

    world.hear(first).await.unwrap();
    let days = world.days_left().await.unwrap();
    assert!((days - 30.0).abs() < 0.1, "{days}");
    assert_eq!(world.screened_to().await.unwrap(), Some(first.id));

    world.hear(Written { id: first.id + 1, ..first }).await.unwrap();
    assert_eq!(world.screened_to().await.unwrap(), Some(first.id));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn posts_of_an_owner_who_left_meanwhile_close(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.catch_up().await.unwrap();
    assert_eq!(world.status().await.unwrap(), Status::Open);

    let discord = Discord::start().await;
    discord.has_thread(THREAD, Vec::new());
    let world = World { discord, ..world };
    world.catch_up().await.unwrap();

    assert_eq!(world.close_reason().await.unwrap().as_deref(), Some("left"));
    assert_eq!(world.logged().await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_whose_thread_is_gone_closes(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    let discord = Discord::start().await;
    discord.has_member(OWNER.user);
    let world = World { discord, ..world };

    world.catch_up().await.unwrap();

    assert_eq!(world.close_reason().await.unwrap().as_deref(), Some("deleted"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_owner_is_asked_in_the_post_and_a_dm(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.ends_in(48, false).await.unwrap();
    world.catch_up().await.unwrap();
    let _ = world.discord.requests();

    world.renew().await.unwrap();

    let requests = world.discord.requests();
    let lines: Vec<_> =
        requests.iter().map(|request| request.line.as_str()).collect();
    assert_eq!(lines, [
        "PATCH channels/50",
        "POST channels/50/messages",
        "POST users/@me/channels",
        "POST channels/1000007/messages",
    ]);
    assert_eq!(requests[0].body["archived"], false);
    for sent in [&requests[1], &requests[3]] {
        let button = format!("market_renew:{}", world.listing);
        assert!(sent.body["components"].to_string().contains(&button));
    }
    let days = world.days_left().await.unwrap();
    assert!((days - 3.0).abs() < 0.1, "{days}");

    world.renew().await.unwrap();
    assert!(world.discord.requests().is_empty());

    world.ends_in(-1, true).await.unwrap();
    world.renew().await.unwrap();
    assert_eq!(world.close_reason().await.unwrap().as_deref(), Some("expired"));
    let entry = format!("1:marketplace:closed:{}", world.listing);
    assert_eq!(world.logged().await.unwrap(), [entry]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_owner_without_optional_dms_is_asked_in_the_post_only(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    no_dms(&world.pool, OWNER.user).await.unwrap();
    world.ends_in(48, false).await.unwrap();
    world.catch_up().await.unwrap();

    world.renew().await.unwrap();

    assert_eq!(world.discord.dms(), []);
    let renewal = store::renewal(&world.pool, world.listing).await.unwrap();
    assert_eq!(renewal, Renewal::NotDue);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_lower_price_is_told_once(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.interested(&[ANN, BEN]).await.unwrap();

    world.reprice("650 EUR").await.unwrap();
    world.tell().await.unwrap();
    assert_eq!(world.discord.dms(), []);

    world.reprice("550 EUR").await.unwrap();
    world.tell().await.unwrap();
    world.tell().await.unwrap();

    let dms = world.discord.dms();
    let users: Vec<_> = dms.iter().map(|(user, _)| *user).collect();
    assert_eq!(users, [ANN, BEN]);
    let (_, text) = &dms[0];
    assert!(text.contains("600 EUR") && text.contains("550 EUR"), "{text}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_price_is_kept_from_those_who_opted_out_or_are_blocked(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.interested(&[ANN, BEN]).await.unwrap();
    no_dms(&world.pool, ANN).await.unwrap();
    let block = NewRestriction {
        guild: OWNER.guild,
        user: BEN,
        action: Action::Trade,
        by: 1,
        reason: None,
        until: None,
    };
    let mut conn = world.pool.acquire().await.unwrap();
    restrictions::restrict(&mut conn, &block).await.unwrap();

    world.reprice("550 EUR").await.unwrap();
    world.tell().await.unwrap();

    assert_eq!(world.discord.dms(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_long_list_is_told_in_parts(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    let users: Vec<i64> = (20..32).collect();
    world.interested(&users).await.unwrap();
    world.reprice("550 EUR").await.unwrap();
    sqlx::query!("DELETE FROM scheduled_tasks").execute(&world.pool).await.unwrap();

    world.tell().await.unwrap();
    let mut told: Vec<_> =
        world.discord.dms().into_iter().map(|(user, _)| user).collect();
    assert_eq!(told.len(), 10);
    assert_eq!(world.queued("market.price").await.unwrap(), 1);

    world.tell().await.unwrap();
    told.extend(world.discord.dms().into_iter().map(|(user, _)| user));
    told.sort_unstable();
    assert_eq!(told, users);
}

async fn no_dms(pool: &PgPool, user: i64) -> TestResult {
    sqlx::query!(
        "INSERT INTO privacy_choices (user_id, feature, allowed)
         VALUES ($1, 'direct_messages', FALSE)",
        user
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_picked_tags_join_those_of_others(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.ends_in(24, true).await.unwrap();
    let forum = [
        (1, "Selling", false),
        (2, "Available", false),
        (3, "Europe", false),
        (4, "GPU", false),
        (5, "Homelab", false),
        (6, "Featured", true),
    ];
    world.discord.has_tags(&forum, &[1, 2, 3, 4, 6]);
    let listing = store::get(&world.pool, world.listing).await.unwrap().unwrap();
    let change = async |picked: &[i64]| {
        let http = &world.discord.http;
        let names = tags::change(http, &world.app, &listing, picked, "1").await;
        let patches: Vec<_> = world
            .discord
            .requests()
            .into_iter()
            .filter(|request| request.line.starts_with("PATCH"))
            .map(|request| request.body)
            .collect();
        (names.unwrap(), patches)
    };

    assert_eq!(change(&[4]).await, (vec!["GPU".to_owned()], vec![]));
    assert_eq!(world.logged().await.unwrap(), Vec::<String>::new());

    let (names, patches) = change(&[5]).await;
    assert_eq!(names, ["Homelab"]);
    let expected = serde_json::json!({ "applied_tags": ["1", "2", "3", "6", "5"] });
    assert_eq!(patches, [expected]);
    assert_eq!(world.logged().await.unwrap(), ["1:marketplace:tags:1"]);
    let days = world.days_left().await.unwrap();
    assert!((days - 30.0).abs() < 0.1, "{days}");
    assert_eq!(world.queued("market.sync").await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_pick_on_a_post_that_just_changed_is_synced_after(pool: PgPool) {
    let world = World::new(pool).await.unwrap();
    world.discord.has_tags(&[(1, "Selling", false), (4, "GPU", false)], &[1]);
    let before = store::get(&world.pool, world.listing).await.unwrap().unwrap();
    sqlx::query!("UPDATE market_listings SET status = 'pending'")
        .execute(&world.pool)
        .await
        .unwrap();
    sqlx::query!("DELETE FROM scheduled_tasks").execute(&world.pool).await.unwrap();

    let http = &world.discord.http;
    tags::change(http, &world.app, &before, &[4], "1").await.unwrap();

    assert_eq!(world.queued("market.sync").await.unwrap(), 1);
}
