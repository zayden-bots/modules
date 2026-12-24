use contracts::Activity;
use sqlx::PgPool;
use ticket::activity::{rewarded_helper, ticket_solved};
use ticket::idle::ThreadActivity;
use ticket::{GuildId, RoleId, ThreadId, UserId};
use zayden_app::applications::Slot;

const OPENER: UserId = UserId::new(1000);
const HELPER: UserId = UserId::new(2000);
const ME: UserId = UserId::new(2);

#[test]
fn the_helper_of_someone_elses_ticket_is_rewarded() {
    assert_eq!(rewarded_helper(OPENER, Some(HELPER), ME), Some(HELPER));
}

#[test]
fn nobody_is_rewarded_without_a_helper() {
    assert_eq!(rewarded_helper(OPENER, None, ME), None);
}

#[test]
fn helping_your_own_ticket_earns_nothing() {
    assert_eq!(rewarded_helper(HELPER, Some(HELPER), ME), None);
}

#[test]
fn the_bot_earns_nothing() {
    assert_eq!(rewarded_helper(OPENER, Some(ME), ME), None);
}

#[test]
fn an_unknown_opener_earns_nobody_anything() {
    assert_eq!(rewarded_helper(ME, Some(HELPER), ME), None);
}

#[test]
fn a_ticket_keeps_its_key_however_often_it_is_solved() {
    let thread = ThreadId::new(812);
    let ev = ticket_solved(GuildId::new(1), Slot::Maria, HELPER, thread);

    assert_eq!(ev.guild, GuildId::new(1));
    assert_eq!(ev.slot, Slot::Maria);
    assert_eq!(ev.user, HELPER);
    assert_eq!(ev.key, "ticket:812");
    assert_eq!(ev.channel, Some(thread.widen()));
    assert_eq!(ev.kind, Activity::TicketSolved);
    assert!(!ev.announce);
    let again = ticket_solved(GuildId::new(1), Slot::Maria, HELPER, thread);
    assert_eq!(again.key, ev.key);
}

async fn helper_of(pool: &PgPool, thread: u64) -> sqlx::Result<Option<i64>> {
    let row = ThreadActivity::find(pool, ThreadId::new(thread)).await?;
    Ok(row.and_then(|row| row.helper_id))
}

#[sqlx::test(
    migrator = "schema::MIGRATOR",
    fixtures(path = "fixtures", scripts("support_idle"))
)]
async fn a_solved_ticket_still_names_its_helper(pool: PgPool) {
    ThreadActivity::pause(&pool, ThreadId::new(11)).await.unwrap();

    assert_eq!(helper_of(&pool, 11).await.unwrap(), Some(2000));
    assert_eq!(helper_of(&pool, 999).await.unwrap(), None);
}

#[sqlx::test(
    migrator = "schema::MIGRATOR",
    fixtures(path = "fixtures", scripts("support_idle"))
)]
async fn a_bot_is_never_the_helper(pool: PgPool) {
    let support = [RoleId::new(100)];
    ThreadActivity::track(
        &pool,
        ThreadId::new(10),
        UserId::new(5000),
        &support,
        true,
    )
    .await
    .unwrap();

    assert_eq!(helper_of(&pool, 10).await.unwrap(), None);
}
