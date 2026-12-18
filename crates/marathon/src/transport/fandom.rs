use reqwest::Client;
use zayden_app::services::fandom;

use crate::error::Result;

const API: &str = "https://marathonthegame.fandom.com/api.php";

pub struct Fandom {
    client: Client,
}

impl Fandom {
    #[must_use]
    pub const fn new(client: Client) -> Self {
        Self { client }
    }

    pub async fn description(&self, title: &str) -> Option<String> {
        self.try_description(title).await.ok().flatten()
    }

    async fn try_description(&self, title: &str) -> Result<Option<String>> {
        Ok(fandom::description(&self.client, API, title).await?)
    }
}
