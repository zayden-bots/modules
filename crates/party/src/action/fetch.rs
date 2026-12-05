use std::sync::Arc;
use std::time::Duration;

use rand::seq::IndexedRandom;
use reqwest::{Client, header};
use serde::Deserialize;
use zayden_core::text::truncate;

use super::{
    Actions,
    Gif,
    Provider,
    Source,
    allowed_url,
    nekobot_allowed,
    nsfwhub_allowed,
    sexcom_allowed,
};
use crate::error::FetchError;

const USER_AGENT: &str = "ZaydenParty (https://github.com/zayden-bots)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const NSFWHUB_TIMEOUT: Duration = Duration::from_secs(10);
const SEXCOM_MEDIA: &str = "https://imagex1.sx.cdn.live";
const SEXCOM_TIMEOUT: Duration = Duration::from_secs(10);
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

#[derive(Deserialize)]
struct NsfwHubResponse {
    status: String,
    image: Option<NsfwHubImage>,
}

#[derive(Deserialize)]
struct NsfwHubImage {
    url: String,
}

#[derive(Deserialize)]
struct SexComPage {
    data: Vec<SexComItem>,
}

#[derive(Deserialize)]
struct SexComItem {
    uri: String,
}

async fn get(
    http: &Client,
    url: &str,
    timeout: Duration,
) -> Result<Vec<u8>, FetchError> {
    read(http.get(url).header(header::USER_AGENT, USER_AGENT).timeout(timeout)).await
}

async fn get_anonymous(
    http: &Client,
    url: &str,
    timeout: Duration,
) -> Result<Vec<u8>, FetchError> {
    read(http.get(url).timeout(timeout)).await
}

async fn read(request: reqwest::RequestBuilder) -> Result<Vec<u8>, FetchError> {
    let mut response = request.send().await?.error_for_status()?;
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

async fn pick_cached<F, Fut>(
    actions: &Actions,
    key: String,
    name: &'static str,
    load: F,
) -> Result<String, FetchError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Vec<String>, FetchError>>,
{
    let list = actions
        .lists
        .try_get_with(key, async {
            let list = load().await?;
            if list.is_empty() {
                return Err(FetchError::Empty(name));
            }
            Ok::<Arc<[String]>, FetchError>(list.into())
        })
        .await
        .map_err(|error| {
            tracing::debug!(%error, name, "list fetch failed");
            FetchError::Empty(name)
        })?;
    list.choose(&mut rand::rng()).cloned().ok_or(FetchError::Empty(name))
}

async fn purrbot(
    http: &Client,
    actions: &Actions,
    url: String,
) -> Result<String, FetchError> {
    pick_cached(actions, url.clone(), "purrbot", || async {
        let bytes = get(http, &url, REQUEST_TIMEOUT).await?;
        let list: PurrbotList = serde_json::from_slice(&bytes)?;
        Ok(list.links)
    })
    .await
}

pub fn sexcom_media_urls(body: &[u8]) -> Result<Vec<String>, FetchError> {
    let page: SexComPage = serde_json::from_slice(body)?;
    Ok(page
        .data
        .into_iter()
        .filter(|item| item.uri.starts_with('/'))
        .filter_map(|item| {
            let stem = item.uri.strip_suffix(".webp")?;
            Some(format!("{SEXCOM_MEDIA}{stem}.gif"))
        })
        .collect())
}

pub async fn fetch(
    http: &Client,
    actions: &Actions,
    source: Source,
) -> Result<Gif, FetchError> {
    let (name, url, credit) = match source.provider {
        Provider::NekosBest => {
            let bytes = get(
                http,
                &format!("https://nekos.best/api/v2/{}?amount=1", source.path),
                REQUEST_TIMEOUT,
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
                return Err(FetchError::NotAllowed("nekobot", source.path));
            }
            let bytes = get(
                http,
                &format!("https://nekobot.xyz/api/image?type={}", source.path),
                REQUEST_TIMEOUT,
            )
            .await?;
            let response: NekobotResponse = serde_json::from_slice(&bytes)?;
            if !response.success {
                return Err(FetchError::Empty("nekobot"));
            }
            ("nekobot", response.message, "nekobot.xyz".to_owned())
        },
        Provider::NsfwHub => {
            if !nsfwhub_allowed(source.path) {
                return Err(FetchError::NotAllowed("nsfwhub", source.path));
            }
            let bytes = get(
                http,
                &format!("https://nsfwhub.onrender.com/nsfw?type={}", source.path),
                NSFWHUB_TIMEOUT,
            )
            .await?;
            let response: NsfwHubResponse = serde_json::from_slice(&bytes)?;
            let image = response
                .image
                .filter(|_| response.status.eq_ignore_ascii_case("ok"))
                .ok_or(FetchError::Empty("nsfwhub"))?;
            ("nsfwhub", image.url, "nsfwhub".to_owned())
        },
        Provider::SexCom => {
            if !sexcom_allowed(source.path) {
                return Err(FetchError::NotAllowed("sex.com", source.path));
            }
            let client = actions
                .sexcom
                .as_ref()
                .ok_or(FetchError::Unconfigured("sex.com"))?;
            let (orientation, tag) = source
                .path
                .split_once('/')
                .ok_or(FetchError::NotAllowed("sex.com", source.path))?;
            let url = format!(
                "https://www.sex.com/portal/api/tags/{tag}/gifs?sexual-orientation={orientation}&order=likeCount&page=1&limit=100"
            );
            let media = pick_cached(actions, url.clone(), "sex.com", || async {
                let body = get_anonymous(client, &url, SEXCOM_TIMEOUT).await?;
                sexcom_media_urls(&body)
            })
            .await?;
            ("sex.com", media, "sex.com".to_owned())
        },
        Provider::NekosLife => {
            let bytes = get(
                http,
                &format!("https://nekos.life/api/v2/img/{}", source.path),
                REQUEST_TIMEOUT,
            )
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
