use sha2::{Digest, Sha256};
use url::Url;

/// What sites add to a link when it is shared.
const TRACKING: [&str; 7] =
    ["si", "feature", "fbclid", "gclid", "igsh", "igshid", "usp"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Print {
    pub name: String,
    pub hash: Vec<u8>,
}

impl Print {
    #[must_use]
    pub fn of_file(name: &str, hash: Sha256) -> Self {
        Self { name: name.to_owned(), hash: hash.finalize().to_vec() }
    }

    #[must_use]
    pub fn of_link(link: &str) -> Option<Self> {
        let hash = Sha256::digest(plain(link)?).to_vec();
        Some(Self { name: link.to_owned(), hash })
    }
}

fn video_id(url: &Url, host: &str) -> Option<String> {
    let mut path = url.path_segments()?;
    let first = path.next()?;
    let id = match host {
        "youtu.be" => first.to_owned(),
        "youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => {
            match first {
                "watch" => url
                    .query_pairs()
                    .find(|(name, _)| name == "v")
                    .map(|(_, id)| id.into_owned())?,
                "shorts" | "live" | "embed" | "v" => path.next()?.to_owned(),
                _ => return None,
            }
        },
        _ => return None,
    };
    (!id.is_empty()).then_some(id)
}

fn plain(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    let host = url.host_str()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let host = host.strip_prefix("m.").unwrap_or(host);
    if let Some(id) = video_id(&url, host) {
        return Some(format!("youtube:{id}"));
    }

    let path = url.path().trim_end_matches('/');
    let mut query: Vec<String> = url
        .query_pairs()
        .filter(|(name, _)| {
            !name.starts_with("utm_") && !TRACKING.contains(&name.as_ref())
        })
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    query.sort_unstable();
    if path.is_empty() && query.is_empty() {
        return None;
    }
    Some(format!("{host}{path}?{}", query.join("&")))
}
