use std::borrow::Cow;

pub const MAX_URL_LEN: usize = 512;

const FORBIDDEN: &str = "<>\"'`()[]{}|\\^@";

#[must_use]
pub fn safe_https(url: &str, hosts: &[&str]) -> Option<String> {
    if url.len() > MAX_URL_LEN {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    if url.chars().any(|c| !c.is_ascii_graphic() || FORBIDDEN.contains(c)) {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest.get(..end)?;
    hosts
        .iter()
        .any(|host| host.eq_ignore_ascii_case(authority))
        .then(|| url.to_owned())
}

#[must_use]
pub fn upgrade_http(url: &str) -> Cow<'_, str> {
    match url.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("http://") => {
            Cow::Owned(format!("https://{}", url.get(7..).unwrap_or_default()))
        },
        _ => Cow::Borrowed(url),
    }
}
