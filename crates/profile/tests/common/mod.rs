use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::profile::{Badge, Field, Progress};
use contracts::{
    ContractError,
    PrivacyFeature,
    PrivacyGroup,
    ProfileSection,
    Section,
    SectionCx,
    SectionInfo,
};
use secrecy::SecretString;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;

pub(crate) const MEMBER: UserId = UserId::new(42);

const fn info(
    key: &'static str,
    label: &'static str,
    order: u8,
    default: bool,
) -> SectionInfo {
    SectionInfo {
        feature: PrivacyFeature {
            key,
            label,
            description: "What others see.",
            group: PrivacyGroup::Profile,
            default,
        },
        order,
    }
}

pub(crate) static LEVEL: SectionInfo = info("test.level", "Level", 10, true);
pub(crate) static CASINO: SectionInfo = info("test.casino", "Casino", 20, true);
pub(crate) static STREAK: SectionInfo =
    info("test.streak", "Watch streak", 80, false);
pub(crate) static BADGES: SectionInfo = info("test.badges", "Badges", 200, true);

pub(crate) enum Fake {
    Shows(&'static SectionInfo, Box<Section>),
    Nothing(&'static SectionInfo),
    Fails(&'static SectionInfo),
    /// Must never be asked.
    Panics(&'static SectionInfo),
}

impl Fake {
    pub(crate) fn shows(info: &'static SectionInfo, section: Section) -> Self {
        Self::Shows(info, Box::new(section))
    }
}

#[async_trait]
impl ProfileSection for Fake {
    fn info(&self) -> &'static SectionInfo {
        match self {
            Self::Shows(info, _)
            | Self::Nothing(info)
            | Self::Fails(info)
            | Self::Panics(info) => info,
        }
    }

    async fn section(
        &self,
        _cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        match self {
            Self::Shows(_, section) => Ok(Some(Section::clone(section))),
            Self::Nothing(_) => Ok(None),
            Self::Fails(_) => Err(ContractError::InvalidAmount(0)),
            Self::Panics(info) => Ok(refuse(info)),
        }
    }
}

fn refuse(info: &SectionInfo) -> Option<Section> {
    assert!(info.feature.key.is_empty(), "{} was loaded", info.feature.key);
    None
}

pub(crate) const fn cx(pool: &PgPool) -> SectionCx<'_> {
    SectionCx {
        pool,
        slot: Slot::Zayden,
        guild: GuildId::new(7),
        user: MEMBER,
        stats: &[],
    }
}

pub(crate) fn fields(fields: &[(&'static str, &str)]) -> Section {
    Section {
        fields: fields
            .iter()
            .map(|(label, value)| Field { label, value: (*value).to_owned() })
            .collect(),
        ..Section::default()
    }
}

pub(crate) fn badges(badges: &[(&str, u32)]) -> Section {
    Section {
        badges: badges
            .iter()
            .map(|(label, colour)| Badge {
                label: (*label).to_owned(),
                colour: *colour,
            })
            .collect(),
        ..Section::default()
    }
}

pub(crate) fn progress(label: &str, done: i64, of: i64) -> Section {
    Section {
        progress: Some(Progress { label: label.to_owned(), done, of }),
        ..Section::default()
    }
}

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
