mod caps;

use arcade::{ArcadeSection, Game, scores};
use contracts::profile::Field;
use contracts::{ProfileSection, Section, SectionCx};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const GUILD: GuildId = GuildId::new(1);
const USER: UserId = UserId::new(10);

async fn award(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    game: Game,
    points: i32,
) -> arcade::Result<()> {
    scores::award(
        pool,
        &caps::caps(pool),
        slot,
        guild.get().cast_signed(),
        USER.get().cast_signed(),
        game,
        points,
    )
    .await
}

async fn section(
    pool: &PgPool,
    slot: Slot,
) -> Result<Option<Section>, contracts::ContractError> {
    let cx = SectionCx { pool, slot, guild: GUILD, user: USER, stats: &[] };
    ArcadeSection.section(&cx).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn game_totals_are_listed_best_first(pool: PgPool) {
    award(&pool, Slot::Zayden, GUILD, Game::Pie, 2).await.unwrap();
    award(&pool, Slot::Zayden, GUILD, Game::Scramble, 3).await.unwrap();
    award(&pool, Slot::Zayden, GUILD, Game::Scramble, 3).await.unwrap();
    award(&pool, Slot::Zayden, GuildId::new(2), Game::Hangman, 7).await.unwrap();
    award(&pool, Slot::Maria, GUILD, Game::Hangman, 7).await.unwrap();

    let found = section(&pool, Slot::Zayden).await.unwrap().unwrap();

    assert_eq!(found.fields, [
        Field { label: "Word Scramble", value: "6 pts".to_owned() },
        Field { label: "Pie Catch", value: "2 pts".to_owned() },
    ]);
    assert_eq!(found.progress, None);
    assert_eq!(found.badges, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_who_never_scored_has_no_section(pool: PgPool) {
    assert_eq!(section(&pool, Slot::Zayden).await.unwrap(), None);
}

#[test]
fn the_section_can_be_switched_off_by_its_key() {
    let info = ArcadeSection.info();

    assert_eq!(info.feature.key, "profile.arcade");
    assert_eq!(info.order, 40);
    assert!(info.feature.default);
}
