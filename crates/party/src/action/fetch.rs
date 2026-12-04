use std::sync::Arc;
use std::time::Duration;

use rand::seq::IndexedRandom;
use reqwest::{Client, header};
use serde::Deserialize;
use zayden_core::text::truncate;

use super::{Actions, Gif, Provider, Source, allowed_url, nekobot_allowed};
use crate::error::FetchError;

const USER_AGENT: &str = "ZaydenParty (https://github.com/zayden-bots)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_BODY: usize = 1 << 20;
const MAX_ANIME_LEN: usize = 200;

#[derive(Deserialize)]
struct NekosBestResponse {
    results: Vec<NekosBestResult>,
}

#[derive(Deserialize)]
struct NekosBestResult {
    url: String,
    anime_name: Option<String>,
}

#[derive(Deserialize)]
struct PurrbotList {
    links: Vec<String>,
}

#[derive(Deserialize)]
struct NekobotResponse {
    success: bool,
    message: String,
}

#[derive(Deserialize)]
struct NekosLifeResponse {
    url: String,
}

async fn get(http: &Client, url: &str) -> Result<Vec<u8>, FetchError> {
    let mut response = http
        .get(url)
        .header(header::USER_AGENT, USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    if response.content_length().is_some_and(|len| len > MAX_BODY as u64) {
        return Err(FetchError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn purrbot(
    http: &Client,
    actions: &Actions,
    url: String,
) -> Result<String, FetchError> {
    let links = actions
        .lists
        .try_get_with(url.clone(), async {
            let bytes = get(http, &url).await?;
            let list: PurrbotList = serde_json::from_slice(&bytes)?;
            if list.links.is_empty() {
                return Err(FetchError::Empty("purrbot"));
            }
            Ok::<Arc<[String]>, FetchError>(list.links.into())
        })
        .await
        .map_err(|error| {
            tracing::debug!(%error, "purrbot list fetch failed");
            FetchError::Empty("purrbot")
        })?;
    links.choose(&mut rand::rng()).cloned().ok_or(FetchError::Empty("purrbot"))
}

pub(crate) async fn fetch(
    http: &Client,
    actions: &Actions,
    source: Source,
) -> Result<Gif, FetchError> {
    let (name, url, credit) = match source.provider {
        Provider::NekosBest => {
            let bytes = get(
                http,
                &format!("https://nekos.best/api/v2/{}?amount=1", source.path),
            )
            .await?;
            let response: NekosBestResponse = serde_json::from_slice(&bytes)?;
            let first = response
                .results
                .into_iter()
                .next()
                .ok_or(FetchError::Empty("nekos.best"))?;
            let credit = match first.anime_name.as_deref().map(str::trim) {
                Some(anime) if !anime.is_empty() => {
                    format!("{} · nekos.best", truncate(anime, MAX_ANIME_LEN, "…"))
                },
                _ => "nekos.best".to_owned(),
            };
            ("nekos.best", first.url, credit)
        },
        Provider::PurrbotSfw => {
            let url = purrbot(
                http,
                actions,
                format!("https://api.purrbot.site/v2/list/sfw/{}/gif", source.path),
            )
            .await?;
            ("purrbot", url, "purrbot.site".to_owned())
        },
        Provider::PurrbotNsfw => {
            let url = purrbot(
                http,
                actions,
                format!("https://api.purrbot.site/v2/list/nsfw/{}/gif", source.path),
            )
            .await?;
            ("purrbot", url, "purrbot.site".to_owned())
        },
        Provider::Nekobot => {
            if !nekobot_allowed(source.path) {
                return Err(FetchError::NotAllowed(source.path));
            }
            let bytes = get(
                http,
                &format!("https://nekobot.xyz/api/image?type={}", source.path),
            )
            .await?;
            let response: NekobotResponse = serde_json::from_slice(&bytes)?;
            if !response.success {
                return Err(FetchError::Empty("nekobot"));
            }
            ("nekobot", response.message, "nekobot.xyz".to_owned())
        },
        Provider::NekosLife => {
            let bytes =
                get(http, &format!("https://nekos.life/api/v2/img/{}", source.path))
                    .await?;
            let response: NekosLifeResponse = serde_json::from_slice(&bytes)?;
            ("nekos.life", response.url, "nekos.life".to_owned())
        },
    };

    if !allowed_url(source.provider, &url) {
        return Err(FetchError::BadUrl(name));
    }
    Ok(Gif { url, credit })
}
