use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use reqwest::{Client, header};
use zayden_app::services::scrape;

use crate::error::Result;

const BASE: &str = "https://marathon-guide.com";
const PAGE_TTL: Duration = Duration::from_hours(8);

pub struct MarathonGuide {
    client: Client,
    weapons_page: Cache<(), Arc<str>>,
}

impl MarathonGuide {
    #[must_use]
    pub fn new(client: Client) -> Self {
        Self {
            client,
            weapons_page: Cache::builder()
                .time_to_live(PAGE_TTL)
                .max_capacity(1)
                .build(),
        }
    }

    pub async fn weapons(&self) -> Result<Arc<str>> {
        if let Some(cached) = self.weapons_page.get(&()).await {
            return Ok(cached);
        }
        let html = self.fetch(&format!("{BASE}/weapons/card")).await?;
        let page: Arc<str> = Arc::from(html);
        self.weapons_page.insert((), Arc::clone(&page)).await;
        Ok(page)
    }

    pub async fn runner(&self, slug: &str) -> Result<String> {
        self.fetch(&format!("{BASE}/runners/{slug}")).await
    }

    pub async fn faction_contracts(&self, slug: &str) -> Result<String> {
        self.fetch(&format!("{BASE}/factions/{slug}/contracts")).await
    }

    pub async fn faction_upgrades(&self, slug: &str) -> Result<String> {
        self.fetch(&format!("{BASE}/factions/{slug}/upgrades")).await
    }

    async fn fetch(&self, url: &str) -> Result<String> {
        let text = self
            .client
            .get(url)
            .header(header::USER_AGENT, scrape::BROWSER_USER_AGENT)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        Ok(text)
    }
}
