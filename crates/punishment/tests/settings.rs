use punishment::settings::{self, PunishmentSettings};
use serenity::all::{GuildId, RoleId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const GUILD: i64 = 1;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_option_left_out_keeps_its_value(pool: PgPool) {
    let empty = settings::get(&pool, GUILD, Slot::Maria).await.unwrap();
    assert_eq!(empty, PunishmentSettings::default());

    settings::set(&pool, GUILD, Slot::Maria, Some(10), None, BY).await.unwrap();
    let saved =
        settings::set(&pool, GUILD, Slot::Maria, None, Some(20), BY).await.unwrap();

    let expected = PunishmentSettings { channel_id: Some(10), role_id: Some(20) };
    assert_eq!(saved, expected);
    assert_eq!(settings::get(&pool, GUILD, Slot::Maria).await.unwrap(), expected);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn slots_do_not_share_settings(pool: PgPool) {
    settings::set(&pool, GUILD, Slot::Maria, Some(10), Some(20), BY).await.unwrap();

    let other = settings::get(&pool, GUILD, Slot::Zayden).await.unwrap();

    assert_eq!(other, PunishmentSettings::default());
}

#[test]
fn only_the_role_can_punish() {
    let guild = GuildId::new(1);
    let role = |id| PunishmentSettings { channel_id: None, role_id: id };

    assert!(role(Some(20)).can_punish(guild, &[RoleId::new(5), RoleId::new(20)]));
    assert!(!role(Some(20)).can_punish(guild, &[RoleId::new(5)]));
    assert!(!role(None).can_punish(guild, &[RoleId::new(5)]));
}

#[test]
fn the_everyone_role_lets_everyone_punish() {
    let settings = PunishmentSettings { channel_id: None, role_id: Some(1) };

    assert!(settings.can_punish(GuildId::new(1), &[]));
}
