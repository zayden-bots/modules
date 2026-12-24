use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use contracts::{ContractError, StatChange, StatListener};
use secrecy::SecretString;
use serenity::all::GuildId;
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder};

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

fn app(pool: &PgPool) -> Arc<AppState> {
    Arc::new(AppState::new(pool.clone(), &config()))
}

/// Keeps every change it hears, and fails afterwards when told to.
#[derive(Default)]
pub(crate) struct Listener {
    pub heard: Mutex<Vec<StatChange>>,
    pub fails: bool,
}

#[async_trait]
impl StatListener for Listener {
    async fn watches(&self, _slot: Slot, _guild: GuildId, _stat: &str) -> bool {
        true
    }

    async fn on_stat(
        &self,
        _conn: &mut PgConnection,
        ev: &StatChange,
    ) -> Result<(), ContractError> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner).push(ev.clone());
        if self.fails { Err(ContractError::InvalidAmount(0)) } else { Ok(()) }
    }
}

pub(crate) fn caps(pool: &PgPool, listener: &Arc<Listener>) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    let listener = Arc::clone(listener);
    builder.offer::<dyn StatListener>("milestones", listener);
    builder.build(app(pool))
}
