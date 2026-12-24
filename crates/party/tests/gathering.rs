mod caps;

use std::sync::Arc;

use async_trait::async_trait;
use contracts::{ContractError, Gathering};
use jiff::Timestamp;
use party::fun::event_candidates;
use party::gathering::attendees;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::presence::Seat;
use zayden_app::state::AppState;
use zayden_core::CapabilityBuilder;

const GUILD: GuildId = GuildId::new(1);
const CHANNEL: GenericChannelId = GenericChannelId::new(5);

/// `None` fails every read.
struct Event(Option<Vec<u64>>);

#[async_trait]
impl Gathering for Event {
    async fn attendees(
        &self,
        _app: &AppState,
        _guild: GuildId,
        channel: GenericChannelId,
    ) -> Result<Option<Vec<UserId>>, ContractError> {
        let users = self.0.as_ref().ok_or(ContractError::InvalidAmount(0))?;
        Ok((channel == CHANNEL)
            .then(|| users.iter().copied().map(UserId::new).collect()))
    }
}

fn ids(users: &[u64]) -> Vec<UserId> {
    users.iter().copied().map(UserId::new).collect()
}

async fn present(
    app: &Arc<AppState>,
    event: Option<Vec<u64>>,
    channel: GenericChannelId,
) -> Vec<UserId> {
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn Gathering>("watch", Arc::new(Event(event)));
    let caps = builder.build(Arc::clone(app));
    attendees(app, &caps, GUILD, Slot::Zayden, channel).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn attendees_are_listed_once_without_seated_bots(pool: PgPool) {
    let app = caps::app(&pool);
    for (user, bot) in [(10, false), (12, true)] {
        let seat = Seat { channel: 9, deafened: false, bot };
        app.presence.update(1, user, Some(seat), Timestamp::now());
    }

    let users = present(&app, Some(vec![10, 11, 10, 12]), CHANNEL).await;
    assert_eq!(users, ids(&[10, 11]));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn no_event_and_a_broken_one_both_mean_nobody(pool: PgPool) {
    let app = caps::app(&pool);
    let elsewhere = GenericChannelId::new(6);

    let without =
        attendees(&app, &caps::caps(&pool), GUILD, Slot::Zayden, CHANNEL).await;
    assert_eq!(without, ids(&[]));
    assert_eq!(present(&app, Some(vec![10, 11]), elsewhere).await, ids(&[]));
    assert_eq!(present(&app, None, CHANNEL).await, ids(&[]));
}

#[test]
fn the_bottle_needs_two_attendees_and_skips_the_spinner() {
    assert_eq!(event_candidates(&ids(&[]), 1), None);
    assert_eq!(event_candidates(&ids(&[2]), 1), None);
    assert_eq!(event_candidates(&ids(&[1, 2]), 1), Some(vec![2]));
    assert_eq!(event_candidates(&ids(&[2, 3]), 1), Some(vec![2, 3]));
}
