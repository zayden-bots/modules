use std::time::{Duration, Instant};

use reqwest::Client;
use tokio::sync::Mutex;

use crate::error::{MarathonError, Result};

const CLEARANCE_TTL: Duration = Duration::from_mins(15);

#[derive(Debug, Clone)]
pub(super) struct Clearance {
    pub(super) cookie: String,
    pub(super) user_agent: String,
    minted_at: Instant,
}

impl Clearance {
    fn is_fresh(&self) -> bool {
        self.minted_at.elapsed() < CLEARANCE_TTL
    }
}

pub(super) async fn ensure(
    client: &Client,
    cf_proxy_url: &str,
    cached: &Mutex<Option<Clearance>>,
) -> Result<Clearance> {
    {
        let guard = cached.lock().await;
        if let Some(c) = guard.as_ref()
            && c.is_fresh()
        {
            return Ok(c.clone());
        }
    }
    mint(client, cf_proxy_url, cached).await
}

pub(super) async fn mint(
    client: &Client,
    cf_proxy_url: &str,
    cached: &Mutex<Option<Clearance>>,
) -> Result<Clearance> {
    let mut guard = cached.lock().await;
    if let Some(c) = guard.as_ref()
        && c.is_fresh()
    {
        return Ok(c.clone());
    }

    let solution = zayden_app::services::cf_proxy::get(
        client,
        cf_proxy_url,
        "https://mobalytics.gg/marathon/weapons",
    )
    .await?;
    let cookie = solution
        .cookies
        .iter()
        .find(|c| c.name == "cf_clearance")
        .map(|c| c.value.clone())
        .ok_or_else(|| {
            MarathonError::CfProxy("no cf_clearance cookie in solution".to_string())
        })?;

    let fresh = Clearance {
        cookie,
        user_agent: solution.user_agent,
        minted_at: Instant::now(),
    };
    *guard = Some(fresh.clone());
    drop(guard);
    Ok(fresh)
}
