use std::collections::HashSet;

use contracts::{Activity, Game};
use levels::{Terms, XpSource, activity_xp, percentages, save_percentages};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const GUILD: i64 = 1_001;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

/// The first unit of the day, in a quiet server that pays in full.
const FIRST: Terms =
    Terms { units: 1, taken: 0, earned: 0, active: 0, percent: 100 };

#[test]
fn the_first_of_the_day_pays_in_full() {
    let xp = XpSource::ALL.map(|source| (source.key(), activity_xp(source, FIRST)));
    assert_eq!(xp, [
        ("trivia", 20),
        ("arcade", 15),
        ("jellyfin", 15),
        ("chess", 40),
        ("counting", 3),
        ("voice", 2),
        ("ticket", 40),
        ("suggestion", 50),
    ]);
}

#[test]
fn at_the_allowance_a_unit_is_worth_half() {
    let xp = XpSource::ALL.map(|source| {
        let terms = Terms { taken: source.allowance(), ..FIRST };
        (source.allowance(), activity_xp(source, terms))
    });
    assert_eq!(xp, [
        (10, 10),
        (10, 8),
        (10, 8),
        (1, 20),
        (50, 2),
        (120, 1),
        (5, 20),
        (3, 25),
    ]);
}

#[test]
fn a_server_pays_less_the_more_it_gave_out() {
    let trivia = |earned, active| {
        activity_xp(XpSource::Trivia, Terms { earned, active, ..FIRST })
    };
    assert_eq!(trivia(450, 0), 10, "three members at least");
    assert_eq!(trivia(450, 3), 10);
    assert_eq!(trivia(450, 6), 13);
    assert_eq!(trivia(900, 6), 10);
    assert_eq!(trivia(4_050, 3), 2, "a tenth is left");
}

#[test]
fn the_percentage_scales_the_amount() {
    let trivia = |percent| activity_xp(XpSource::Trivia, Terms { percent, ..FIRST });
    assert_eq!([100, 50, 13, 12, 0].map(trivia), [20, 10, 3, 2, 0]);
}

#[test]
fn a_grant_is_never_below_one() {
    let worst = Terms { taken: 100_000, earned: 1_000_000, percent: 1, ..FIRST };
    for source in XpSource::ALL {
        assert_eq!(activity_xp(source, worst), 1, "{source:?}");
        assert_eq!(activity_xp(source, Terms { percent: 0, ..worst }), 0);
        assert_eq!(activity_xp(source, Terms { units: 0, ..worst }), 0);
    }
}

#[test]
fn units_multiply_the_amount() {
    let voice = |units| activity_xp(XpSource::Voice, Terms { units, ..FIRST });
    assert_eq!([1, 10, 65_535].map(voice), [2, 20, 131_070]);
}

#[test]
fn every_activity_has_its_source() {
    let of = [
        (Activity::AnswerCorrect, XpSource::Trivia, 1),
        (Activity::GameWon(Game::Arcade), XpSource::Arcade, 1),
        (Activity::GameWon(Game::Jellyfin), XpSource::Jellyfin, 1),
        (Activity::GameWon(Game::Chess), XpSource::Chess, 1),
        (Activity::Counted, XpSource::Counting, 1),
        (Activity::VoiceTime { minutes: 7 }, XpSource::Voice, 7),
        (Activity::TicketSolved, XpSource::Ticket, 1),
        (Activity::SuggestionAccepted, XpSource::Suggestion, 1),
    ];
    for (kind, source, units) in of {
        assert_eq!(XpSource::of(kind), (source, units), "{kind:?}");
    }
    let keys: HashSet<_> = XpSource::ALL.iter().map(|source| source.key()).collect();
    let labels: HashSet<_> =
        XpSource::ALL.iter().map(|source| source.label()).collect();
    assert_eq!((keys.len(), labels.len()), (8, 8));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn percentages_round_trip(pool: PgPool) {
    let full = XpSource::ALL.map(|source| (source, 100)).to_vec();
    assert_eq!(percentages(&pool, GUILD).await.unwrap(), full);

    let mut conn = pool.acquire().await.unwrap();
    let rows =
        [(XpSource::Voice, 0), (XpSource::Trivia, 50), (XpSource::Chess, 100)];
    save_percentages(&mut conn, GUILD, &rows, BY).await.unwrap();
    let saved = percentages(&pool, GUILD).await.unwrap();
    assert_eq!(
        saved.iter().filter(|(_, percent)| *percent != 100).collect::<Vec<_>>(),
        [&(XpSource::Trivia, 50), &(XpSource::Voice, 0)]
    );
    assert_eq!(percentages(&pool, GUILD + 1).await.unwrap(), full);

    save_percentages(&mut conn, GUILD, &full, BY).await.unwrap();
    assert_eq!(percentages(&pool, GUILD).await.unwrap(), full);
    let rows =
        sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM guild_xp_sources"#)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rows, 0, "100 needs no row");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_bad_percentage_saves_nothing(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    let rows = [(XpSource::Arcade, 10), (XpSource::Voice, 101)];
    assert!(save_percentages(&mut conn, GUILD, &rows, BY).await.is_err());
    let saved = percentages(&pool, GUILD).await.unwrap();
    assert!(saved.iter().all(|(_, percent)| *percent == 100));
}
