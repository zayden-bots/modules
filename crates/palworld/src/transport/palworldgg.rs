use std::collections::HashMap;

use reqwest::Client;

use super::cloudflare::fetch_html;
use crate::model::Element;
use crate::parse;

pub struct PalworldGg {
    client: Client,
    cf_proxy_url: Option<String>,
}

impl PalworldGg {
    #[must_use]
    pub const fn new(client: Client, cf_proxy_url: Option<String>) -> Self {
        Self { client, cf_proxy_url }
    }

    pub async fn pal_description(&self, slug: &str) -> Option<String> {
        let url = format!("https://palworld.gg/pal/{slug}");
        let html = fetch_html(&self.client, self.cf_proxy_url.as_deref(), &url)
            .await
            .ok()?;
        parse::og_description(&html)
    }

    pub async fn elements_index(&self) -> Option<HashMap<String, Vec<Element>>> {
        let html = fetch_html(
            &self.client,
            self.cf_proxy_url.as_deref(),
            "https://palworld.gg/pals",
        )
        .await
        .ok()?;
        let index = parse::pal_elements_index(&html);
        (!index.is_empty()).then_some(index)
    }
}
