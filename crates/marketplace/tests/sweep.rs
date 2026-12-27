use marketplace::fields::{Details, Kind, Payer, Terms};
use marketplace::store::{self, Begun, Named, Status, Submit, TradeStatus};
use marketplace::sweep::upkeep;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::drafts;
use zayden_app::reputation::Member;
use zayden_app::restrictions::{self, Action, NewRestriction};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const OWNER: Member = Member { guild: 1, slot: Slot::Zayden, user: 7 };
const ANN: i64 = 8;

/// A post with a trade that waits for Ann, on a server with a log channel.
async fn named(pool: &PgPool) -> TestResult<(i64, i64)> {
    let details = Details {
        item: "RTX 3090".to_owned(),
        condition: "Good".to_owned(),
        price: "600 EUR".to_owned(),
        country: "Germany".to_owned(),
        ships_to: "EU".to_owned(),
    };
    let mut conn = pool.acquire().await?;
    let fields = serde_json::to_value(details)?;
    drafts::save(&mut conn, store::draft(OWNER, Kind::Sell), &fields).await?;
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
         VALUES (300, 'zayden', 'default', 300, 'z')"
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO mod_log_channels (guild_id, source, channel_id)
         VALUES (1, 'all', 90)"
    )
    .execute(&mut *conn)
    .await?;

    let submit = Submit {
        owner: OWNER,
        application: 300,
        kind: Kind::Sell,
        terms: Some(Terms {
            payer: Payer::Buyer,
            local_pickup: false,
            has_drives: false,
        }),
        daily_posts: 3,
    };
    let begun = store::begin(&mut conn, &submit).await?;
    let Begun::Posting(listing) = begun else {
        return Err(format!("{begun:?}").into());
    };
    store::opened(&mut *conn, listing.id, 50).await?;
    let _ = store::interest(&mut conn, listing.id, ANN).await?;
    let named = store::name_partner(&mut conn, listing.id, ANN, true).await?;
    let Named::Asked(trade) = named else {
        return Err(format!("{named:?}").into());
    };
    Ok((listing.id, trade.id))
}

async fn logged(pool: &PgPool) -> TestResult<Vec<String>> {
    let keys = sqlx::query_scalar!(
        "SELECT key FROM scheduled_tasks WHERE kind = 'platform.log' ORDER BY key"
    )
    .fetch_all(pool)
    .await?;
    Ok(keys)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_unanswered_trade_lapses_and_is_logged_once(pool: PgPool) {
    let (listing, trade) = named(&pool).await.unwrap();
    upkeep(&pool).await;
    assert_eq!(logged(&pool).await.unwrap(), Vec::<String>::new());
    sqlx::query!("UPDATE market_trades SET confirm_by = now() - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();

    upkeep(&pool).await;
    upkeep(&pool).await;

    let found = store::trade(&pool, trade).await.unwrap().unwrap();
    assert_eq!(found.status, TradeStatus::Lapsed);
    let post = store::get(&pool, listing).await.unwrap().unwrap();
    assert_eq!(post.status, Status::Closed);
    let entries = logged(&pool).await.unwrap();
    assert_eq!(entries, [
        format!("1:marketplace:closed:{listing}"),
        format!("1:marketplace:lapsed:{trade}"),
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_trade_waits_while_the_module_is_off(pool: PgPool) {
    let (_, trade) = named(&pool).await.unwrap();
    let switch = async |on: bool| {
        sqlx::query!(
            "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
             VALUES (1, 'zayden', 'marketplace', $1)
             ON CONFLICT (guild_id, slot, module) DO UPDATE SET enabled = $1",
            on
        )
        .execute(&pool)
        .await
        .unwrap();
    };
    let reminders = async || {
        sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM scheduled_tasks
               WHERE key LIKE '%:reminder'"#
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    switch(false).await;
    sqlx::query!("UPDATE market_trades SET confirm_by = now() - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();

    upkeep(&pool).await;
    upkeep(&pool).await;

    let found = store::trade(&pool, trade).await.unwrap().unwrap();
    assert_eq!(found.status, TradeStatus::Waiting);
    assert_eq!(reminders().await, 0);

    switch(true).await;
    sqlx::query!(
        "UPDATE market_trades SET confirm_by = confirm_by - interval '1 hour'"
    )
    .execute(&pool)
    .await
    .unwrap();
    upkeep(&pool).await;

    assert_eq!(reminders().await, 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_block_from_elsewhere_ends_posts_and_trades(pool: PgPool) {
    let (listing, trade) = named(&pool).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    restrictions::restrict(&mut conn, &NewRestriction {
        guild: OWNER.guild,
        user: OWNER.user,
        action: Action::Trade,
        by: 10,
        reason: None,
        until: None,
    })
    .await
    .unwrap();

    upkeep(&pool).await;

    let found = store::trade(&pool, trade).await.unwrap().unwrap();
    assert_eq!(found.status, TradeStatus::Void);
    let post = store::get(&pool, listing).await.unwrap().unwrap();
    assert_eq!(post.status, Status::Closed);
    let entries = logged(&pool).await.unwrap();
    assert_eq!(entries.len(), 2, "{entries:?}");
}
