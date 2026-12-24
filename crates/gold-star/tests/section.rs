use contracts::privacy::DIRECT_MESSAGES;
use contracts::profile::Field;
use contracts::{ProfileSection, SectionCx};
use gold_star::section::INFO;
use gold_star::{GoldStarError, GoldStarRow, GoldStarSection, Stars};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{HandlerError, as_i64};

const GIVER: UserId = UserId::new(100);
const EMPTY: UserId = UserId::new(200);
const TARGET: UserId = UserId::new(900);

const fn cx(pool: &PgPool, user: UserId, slot: Slot) -> SectionCx<'_> {
    SectionCx { pool, slot, guild: GuildId::new(7), user, stats: &[] }
}

async fn choose(pool: &PgPool, feature: &str, shared: bool) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    let user = as_i64(TARGET.get());
    zayden_app::privacy::set(&mut conn, user, &[(feature, shared)]).await
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("gold_stars"))]
async fn the_section_shows_stars_and_given(pool: PgPool) {
    GoldStarRow::give_star(&pool, Slot::Zayden, GIVER, "giver", TARGET, "target")
        .await
        .unwrap();

    let section = GoldStarSection
        .section(&cx(&pool, GIVER, Slot::Zayden))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(section.fields, [
        Field { label: "Stars", value: "1".to_owned() },
        Field { label: "Given", value: "1".to_owned() },
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("gold_stars"))]
async fn there_is_no_section_without_stars(pool: PgPool) {
    for (user, slot) in
        [(EMPTY, Slot::Zayden), (TARGET, Slot::Zayden), (GIVER, Slot::Maria)]
    {
        let section = GoldStarSection.section(&cx(&pool, user, slot)).await.unwrap();
        assert_eq!(section, None, "{user}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn hidden_stars_are_refused_to_others_only(pool: PgPool) {
    Stars::check(&pool, GIVER, TARGET).await.unwrap();

    choose(&pool, DIRECT_MESSAGES.key, false).await.unwrap();
    Stars::check(&pool, GIVER, TARGET).await.unwrap();

    choose(&pool, INFO.feature.key, false).await.unwrap();
    let refused = Stars::check(&pool, GIVER, TARGET).await.unwrap_err();
    assert!(matches!(refused, GoldStarError::Private));
    assert_eq!(
        HandlerError::from(refused).user_message(),
        Some("They keep their stars private.")
    );
    Stars::check(&pool, TARGET, TARGET).await.unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn stars_stay_hidden_when_choices_cannot_be_read(pool: PgPool) {
    pool.close().await;

    assert!(Stars::check(&pool, GIVER, TARGET).await.is_err());
}
