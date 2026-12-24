use contracts::profile::Field;
use contracts::{Kinship, ProfileSection, Relation, Section, SectionCx};
use family::{
    FamilyError,
    FamilyKinship,
    FamilyRow,
    FamilySection,
    SECTION,
    ensure_shared,
};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const GUILD: GuildId = GuildId::new(1);
const OTHER_GUILD: GuildId = GuildId::new(2);
const FOCUS: UserId = UserId::new(10);

macro_rules! relation {
    ($pool:expr, $guild:expr, $a:expr, $b:expr) => {{
        let mut conn = $pool.acquire().await.unwrap();
        FamilyKinship
            .relation(&mut conn, $guild, UserId::new($a), UserId::new($b))
            .await
            .unwrap()
    }};
}

macro_rules! block {
    ($pool:expr, $by:expr, $blocked:expr) => {
        FamilyRow {
            guild_id: 1,
            id: $by,
            username: "blocker".to_string(),
            blocked_ids: vec![$blocked],
            ..Default::default()
        }
        .save(&$pool)
        .await
        .unwrap()
    };
}

macro_rules! section {
    ($pool:expr, $user:expr) => {
        FamilySection
            .section(&SectionCx {
                pool: &$pool,
                slot: Slot::Zayden,
                guild: GUILD,
                user: UserId::new($user),
                stats: &[],
            })
            .await
            .unwrap()
    };
}

fn count(label: &'static str, value: &str) -> Field {
    Field { label, value: value.to_string() }
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("family_graph"))]
async fn partners_and_parents_are_found_from_either_side(pool: PgPool) {
    assert_eq!(relation!(pool, GUILD, 10, 11), Relation::Partners);
    assert_eq!(relation!(pool, GUILD, 11, 10), Relation::Partners);
    assert_eq!(relation!(pool, GUILD, 10, 12), Relation::ParentChild);
    assert_eq!(relation!(pool, GUILD, 12, 10), Relation::ParentChild);
    assert_eq!(relation!(pool, GUILD, 10, 14), Relation::None);
    assert_eq!(relation!(pool, GUILD, 10, 10), Relation::None);
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("family_graph"))]
async fn relations_stay_in_their_server(pool: PgPool) {
    assert_eq!(relation!(pool, GUILD, 10, 40), Relation::None);
    assert_eq!(relation!(pool, OTHER_GUILD, 10, 40), Relation::Partners);
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("family_graph"))]
async fn a_block_by_either_one_wins(pool: PgPool) {
    block!(pool, 10, 11);
    block!(pool, 12, 10);

    assert_eq!(relation!(pool, GUILD, 10, 11), Relation::Blocked);
    assert_eq!(relation!(pool, GUILD, 11, 10), Relation::Blocked);
    assert_eq!(relation!(pool, GUILD, 10, 12), Relation::Blocked);
    assert_eq!(relation!(pool, GUILD, 12, 10), Relation::Blocked);
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("family_graph"))]
async fn parent_and_child_win_over_partners(pool: PgPool) {
    FamilyRow {
        guild_id: 1,
        id: 10,
        username: "focus".to_string(),
        partner_ids: vec![12],
        ..Default::default()
    }
    .save(&pool)
    .await
    .unwrap();

    assert_eq!(relation!(pool, GUILD, 10, 12), Relation::ParentChild);
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("family_graph"))]
async fn partners_are_listed_from_both_columns(pool: PgPool) {
    FamilyRow {
        guild_id: 1,
        id: 10,
        username: "focus".to_string(),
        partner_ids: vec![5],
        ..Default::default()
    }
    .save(&pool)
    .await
    .unwrap();

    let mut conn = pool.acquire().await.unwrap();

    assert_eq!(
        FamilyKinship.partners(&mut conn, GUILD, FOCUS).await.unwrap(),
        vec![UserId::new(5), UserId::new(11)]
    );
    assert_eq!(
        FamilyKinship.partners(&mut conn, OTHER_GUILD, FOCUS).await.unwrap(),
        vec![UserId::new(40)]
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("family_graph"))]
async fn the_section_counts_each_kind_of_relative(pool: PgPool) {
    assert_eq!(
        section!(pool, 10),
        Some(Section {
            fields: vec![
                count("Partners", "1"),
                count("Children", "1"),
                count("Parents", "1"),
            ],
            ..Section::default()
        })
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("family_graph"))]
async fn the_section_leaves_out_zeros(pool: PgPool) {
    assert_eq!(
        section!(pool, 12),
        Some(Section { fields: vec![count("Parents", "1")], ..Section::default() })
    );
    assert_eq!(section!(pool, 9_999), None);
}

#[test]
fn the_section_is_shown_by_default() {
    assert_eq!(FamilySection.info(), &SECTION);
    assert_eq!(SECTION.feature.key, "profile.family");
    assert_eq!(SECTION.order, 70);
    assert!(SECTION.feature.default);
    assert!(SECTION.feature.description.len() < 100);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_private_family_is_shown_to_its_owner_only(pool: PgPool) {
    let other = UserId::new(11);
    ensure_shared(&pool, other, &[FOCUS, other]).await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    zayden_app::privacy::set(&mut conn, 10, &[(SECTION.feature.key, false)])
        .await
        .unwrap();

    ensure_shared(&pool, FOCUS, &[FOCUS, other]).await.unwrap();
    let refused = ensure_shared(&pool, other, &[other, FOCUS]).await;
    assert!(
        matches!(refused, Err(FamilyError::Private(user)) if user == FOCUS),
        "{refused:?}"
    );
}
