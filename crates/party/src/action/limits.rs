use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use reqwest::{Client, Proxy};
use zayden_core::cooldown::Cooldowns;

pub const EMOTE_COOLDOWN: Duration = Duration::from_secs(5);
pub const REPORT_COOLDOWN: Duration = Duration::from_secs(60);
pub const SEXCOM_PROXY_ENV: &str = "SEXCOM_PROXY_URL";
const LIST_TTL: Duration = Duration::from_hours(6);
const LIST_CAPACITY: u64 = 256;

pub struct Actions {
    pub(crate) lists: Cache<String, Arc<[String]>>,
    pub(crate) sexcom: Option<Client>,
    reports: Cooldowns<u64>,
}

impl Actions {
    #[must_use]
    pub fn new() -> Self {
        Self {
            lists: Cache::builder()
                .max_capacity(LIST_CAPACITY)
                .time_to_live(LIST_TTL)
                .build(),
            sexcom: sexcom_client(),
            reports: Cooldowns::new(),
        }
    }

    #[must_use]
    pub const fn sexcom_enabled(&self) -> bool {
        self.sexcom.is_some()
    }

    #[must_use]
    pub fn try_report(&self, user: u64) -> bool {
        self.reports.try_acquire(user, REPORT_COOLDOWN).is_ok()
    }
}

fn sexcom_client() -> Option<Client> {
    let url = std::env::var(SEXCOM_PROXY_ENV).ok()?;
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    Proxy::all(url)
        .and_then(|proxy| Client::builder().proxy(proxy).build())
        .inspect_err(|error| tracing::warn!(%error, "sex.com proxy is invalid"))
        .ok()
}

impl Default for Actions {
    fn default() -> Self {
        Self::new()
    }
}
