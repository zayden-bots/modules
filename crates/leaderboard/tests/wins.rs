use contracts::profile::Badge;
use contracts::{ContractError, ProfileSection, Section, SectionCx};
use jiff::civil::{Date, date};
use jiff_sqlx::ToSqlx;
use leaderboard::WinsSection;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const GUILD: i64 = 10;
const USER: i64 = 100;
const FIRST: Date = date(2026, 11, 30);
const SECOND: Date = date(2026, 12, 7);
const MONTH: Date = date(2026, 11, 1);

#[derive(Clone, Copy)]
struct Win {
    rule: &'static str,
    start: Date,
    place: i16,
    guild: Option<i64>,
    slot: Slot,
    board: &'static str,
    period: &'static str,
    user: i64,
}

const WIN: Win = Win {
    rule: "podium:1",
    start: FIRST,
    place: 1,
    guild: Some(GUILD),
    slot: Slot::Zayden,
    board: "party.trivia",
    period: "week",
    user: USER,
};

#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax"
)]
async fn store(pool: &PgPool, wins: &[Win]) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO guilds (id) VALUES (10), (11) ON CONFLICT DO NOTHING")
        .execute(pool)
        .await?;
    for win in wins {
        sqlx::query!(
            "INSERT INTO podium_results
                 (rule, period_start, place, guild_id, slot, board, period, user_id, value)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 5)",
            win.rule,
            win.start.to_sqlx() as jiff_sqlx::Date,
            win.place,
            win.guild,
            win.slot.as_str(),
            win.board,
            win.period,
            win.user
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn section(pool: &PgPool) -> Result<Option<Section>, ContractError> {
    let cx = SectionCx {
        pool,
        slot: Slot::Zayden,
        guild: GuildId::new(GUILD.cast_unsigned()),
        user: UserId::new(USER.cast_unsigned()),
        stats: &[],
    };
    WinsSection.section(&cx).await
}

fn gold(label: &str) -> Badge {
    Badge { label: label.to_owned(), colour: 0xf1_c4_0f }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn first_places_become_badges_with_the_latest_first(pool: PgPool) {
    store(&pool, &[
        WIN,
        Win { start: SECOND, ..WIN },
        // The same week, settled by a second rule for another role.
        Win { rule: "podium:2", start: SECOND, ..WIN },
        Win { rule: "podium:3", start: MONTH, period: "month", ..WIN },
        Win { rule: "podium:4", board: "levels.voice", ..WIN },
    ])
    .await
    .unwrap();

    let shown = section(&pool).await.unwrap().unwrap();

    assert_eq!(shown.badges, [
        gold("Party trivia weekly ×2"),
        gold("Levels voice weekly"),
        gold("Party trivia monthly"),
    ]);
    assert_eq!(shown.fields, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_own_first_places_of_this_server_and_bot_count(pool: PgPool) {
    store(&pool, &[
        Win { place: 2, ..WIN },
        Win { user: USER + 1, ..WIN },
        Win { rule: "podium:2", guild: Some(11), ..WIN },
        Win { rule: "gambling.lotto:zayden", guild: None, ..WIN },
        Win { rule: "podium:3", slot: Slot::Maria, ..WIN },
    ])
    .await
    .unwrap();

    assert_eq!(section(&pool).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn at_most_six_wins_are_shown(pool: PgPool) {
    let boards =
        ["fake.a", "fake.b", "fake.c", "fake.d", "fake.e", "fake.f", "fake.g"];
    let wins: Vec<_> =
        boards.into_iter().map(|board| Win { rule: board, board, ..WIN }).collect();
    store(&pool, &wins).await.unwrap();

    let shown = section(&pool).await.unwrap().unwrap();

    assert_eq!(shown.badges.len(), 6);
    assert_eq!(shown.badges[5], gold("Fake f weekly"));
}
