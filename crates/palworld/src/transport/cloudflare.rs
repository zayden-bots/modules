use reqwest::{Client, header};
use zayden_app::services::{cf_proxy, scrape};

use crate::error::Result;

pub(super) async fn fetch_html(
    client: &Client,
    cf_proxy_url: Option<&str>,
    target: &str,
) -> Result<String> {
    match cf_proxy_url {
        Some(url) => get_rendered(client, url, target).await,
        None => Ok(client
            .get(target)
            .header(header::USER_AGENT, scrape::BROWSER_USER_AGENT)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?),
    }
}

async fn get_rendered(
    client: &Client,
    cf_proxy_url: &str,
    target: &str,
) -> Result<String> {
    let solution = cf_proxy::get(client, cf_proxy_url, target).await?;
    Ok(solution.html)
}
