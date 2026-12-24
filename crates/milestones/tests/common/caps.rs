use std::path::PathBuf;
use std::sync::Arc;

use contracts::{LedgerStats, StatInfo, StatSource};
use secrecy::SecretString;
use sqlx::PgPool;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder};

use crate::common::OF;

static STATS: [StatInfo; 1] = [StatInfo {
    key: OF.stat,
    label: "Party trivia",
    prefix: "",
    suffix: " points in party trivia",
    flag: false,
}];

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

/// Capabilities in which the `party` module owns the stat of `OF`.
pub(crate) fn ledger(app: &Arc<AppState>) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn StatSource>("party", Arc::new(LedgerStats(&STATS)));
    builder.build(Arc::clone(app))
}
