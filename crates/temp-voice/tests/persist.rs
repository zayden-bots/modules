//! Who may turn a channel's persistence on and off: staff for any channel, and
//! holders of an allowed role for one of their own.

use serenity::all::{ChannelId, RoleId, UserId};
use sqlx::PgPool;
use temp_voice::error::PermissionError;
use temp_voice::staff::PersistAccess;
use temp_voice::{TempVoiceError, VoiceChannelRow, actions};

const CHANNEL: ChannelId = ChannelId::new(100);
const SECOND_CHANNEL: ChannelId = ChannelId::new(101);
const OWNER: UserId = UserId::new(1);
const TRUSTED: UserId = UserId::new(2);
const STRANGER: UserId = UserId::new(3);

async fn is_persistent(pool: &PgPool, channel: ChannelId) -> Option<bool> {
    let row = VoiceChannelRow::get(pool, channel).await.ok()??;
    Some(row.is_persistent())
}

#[test]
fn only_an_allowed_role_gives_access() {
    let held = [RoleId::new(200), RoleId::new(201)];

    assert_eq!(PersistAccess::by_role(&held, &[]), PersistAccess::None);
    assert_eq!(PersistAccess::by_role(&held, &[300]), PersistAccess::None);
    assert_eq!(PersistAccess::by_role(&[], &[200]), PersistAccess::None);
    assert_eq!(PersistAccess::by_role(&held, &[300, 201]), PersistAccess::Own);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_owner_without_an_allowed_role_changes_nothing(pool: PgPool) {
    for row in [
        VoiceChannelRow::new(CHANNEL, OWNER),
        VoiceChannelRow::new_persistent(SECOND_CHANNEL, OWNER),
    ] {
        row.clone().save(&pool).await.unwrap();
        let result = actions::persist(&pool, row, OWNER, PersistAccess::None).await;
        assert!(matches!(
            result,
            Err(TempVoiceError::MissingPermissions(PermissionError::NotStaff))
        ));
    }

    assert_eq!(is_persistent(&pool, CHANNEL).await, Some(false));
    assert_eq!(is_persistent(&pool, SECOND_CHANNEL).await, Some(true));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_allowed_role_only_covers_channels_of_your_own(pool: PgPool) {
    let mut row = VoiceChannelRow::new(CHANNEL, OWNER);
    row.trust(TRUSTED);
    row.clone().save(&pool).await.unwrap();

    for user in [TRUSTED, STRANGER] {
        let result =
            actions::persist(&pool, row.clone(), user, PersistAccess::Own).await;
        assert!(matches!(
            result,
            Err(TempVoiceError::MissingPermissions(PermissionError::NotOwner))
        ));
    }

    assert_eq!(is_persistent(&pool, CHANNEL).await, Some(false));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_allowed_role_keeps_one_channel_at_a_time(pool: PgPool) {
    let first = VoiceChannelRow::new(CHANNEL, OWNER);
    let second = VoiceChannelRow::new(SECOND_CHANNEL, OWNER);
    first.clone().save(&pool).await.unwrap();
    second.clone().save(&pool).await.unwrap();

    let own = PersistAccess::Own;
    actions::persist(&pool, first, OWNER, own).await.unwrap();
    let result = actions::persist(&pool, second.clone(), OWNER, own).await;
    assert!(matches!(result, Err(TempVoiceError::MaxChannels)));

    let first = VoiceChannelRow::get(&pool, CHANNEL).await.unwrap().unwrap();
    actions::persist(&pool, first, OWNER, own).await.unwrap();
    actions::persist(&pool, second, OWNER, own).await.unwrap();

    assert_eq!(is_persistent(&pool, CHANNEL).await, Some(false));
    assert_eq!(is_persistent(&pool, SECOND_CHANNEL).await, Some(true));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn staff_can_persist_any_number_of_channels(pool: PgPool) {
    let someone_elses = VoiceChannelRow::new(CHANNEL, OWNER);
    someone_elses.clone().save(&pool).await.unwrap();
    let not_saved_yet = VoiceChannelRow::new(SECOND_CHANNEL, STRANGER);

    for row in [someone_elses, not_saved_yet] {
        actions::persist(&pool, row, STRANGER, PersistAccess::Any).await.unwrap();
    }

    assert_eq!(is_persistent(&pool, CHANNEL).await, Some(true));
    assert_eq!(is_persistent(&pool, SECOND_CHANNEL).await, Some(true));
}
