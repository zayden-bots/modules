use reqwest::Client;
use zayden_app::services::cf_proxy;

use crate::error::Result;

pub(super) async fn get_rendered(
    client: &Client,
    cf_proxy_url: &str,
    target: &str,
) -> Result<String> {
    let solution = cf_proxy::get(client, cf_proxy_url, target).await?;
    Ok(solution.html)
}
