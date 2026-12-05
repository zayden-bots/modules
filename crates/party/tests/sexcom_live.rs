use std::collections::HashSet;

use party::action::{ADULT, Actions, Provider, allowed_url, fetch};

#[tokio::test]
#[ignore = "live network; needs SEXCOM_PROXY_URL"]
async fn sexcom_sources_fetch_through_proxy() {
    let actions = Actions::new();
    assert!(actions.sexcom_enabled());
    let http = reqwest::Client::new();
    let mut seen = HashSet::new();
    for action in ADULT {
        for source in action.sources {
            if source.provider != Provider::SexCom || !seen.insert(source.path) {
                continue;
            }
            let gif = fetch(&http, &actions, *source).await.unwrap();
            assert!(allowed_url(Provider::SexCom, &gif.url), "{}", gif.url);
            println!("{} {}", source.path, gif.url);
        }
    }
}
