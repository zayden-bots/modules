use std::path::PathBuf;
use std::sync::Arc;

use secrecy::SecretString;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;

fn config() -> BotConfig {
    BotConfig {
        discord_token: SecretString::from("test-bot-token"),
        bungie_api_key: None,
        ai_provider_key: None,
        google_api_key: None,
        discord_client_secret: None,
        spotify: None,
        ai_api_endpoint: String::new(),
        ai_model: String::new(),
        ai_model_structured: String::new(),
        ai_model_pro: String::new(),
        bot_owner: 0,
        zayden_guild: 0,
        llamad2_guild: 0,
        zayden_id: 0,
        maria_id: None,
        auto_leave: false,
        error_log_webhook: None,
        normal_log_webhook: None,
        cf_proxy_url: None,
        deadlock_api_key: None,
        youtube_cookies: None,
        palworld_paldex_url: None,
        palworld_palcalc_url: None,
        palworld_save_dir: None,
        palworld_uploads_dir: PathBuf::new(),
        pelican: None,
        jellyfin: None,
        hosting: None,
        redirect_uri: String::new(),
        dashboard_url: String::new(),
        bind_addr: String::new(),
        invite_url: None,
        upgrade_url: None,
        kofi_verification_token: None,
        patreon: None,
        youtube: None,
        discord_sku_pro: None,
        discord_sku_ultra: None,
        radio_stations: Arc::from(Vec::new()),
    }
}

pub(crate) fn app(pool: &PgPool) -> Arc<AppState> {
    Arc::new(AppState::new(pool.clone(), &config()))
}

async fn seed_user(pool: &PgPool, user: UserId) -> sqlx::Result<()> {
    zayden_app::parents::ensure_user(pool, user.get().cast_signed(), "test").await
}

pub(crate) async fn seed_carryover(
    pool: &PgPool,
    slot: Slot,
    user: UserId,
    total_xp: i64,
) -> sqlx::Result<()> {
    seed_user(pool, user).await?;
    sqlx::query!(
        "INSERT INTO level_carryover (slot, user_id, total_xp, message_count) VALUES ($1, $2, $3, 0)",
        slot.as_str(),
        user.get().cast_signed(),
        total_xp
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub(crate) async fn seed_guild_row(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: UserId,
    xp: i32,
    level: i32,
    total_xp: i64,
) -> sqlx::Result<()> {
    seed_user(pool, user).await?;
    zayden_app::parents::ensure_guild(pool, guild.get().cast_signed()).await?;
    sqlx::query!(
        "INSERT INTO guild_levels (slot, guild_id, user_id, xp, level, total_xp, message_count, last_xp)
        VALUES ($1, $2, $3, $4, $5, $6, 1, now() - interval '1 hour')",
        slot.as_str(),
        guild.get().cast_signed(),
        user.get().cast_signed(),
        xp,
        level,
        total_xp
    )
    .execute(pool)
    .await?;
    Ok(())
}
