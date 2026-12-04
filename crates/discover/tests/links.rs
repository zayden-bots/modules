use discover::animal::Animal;
use discover::links::{MAX_URL_LEN, safe_https, upgrade_http};

const DOG: &[&str] = &["images.dog.ceo"];

#[test]
fn accepts_fixture_urls() {
    assert!(
        safe_https(
            "https://images.dog.ceo/breeds/terrier-kerryblue/n02093859_2055.jpg",
            DOG
        )
        .is_some()
    );
    assert!(
        safe_https(
            "https://cataas.com/cat/HSENVDU4ZMqy7KQ0?position=center",
            Animal::Cat.hosts()
        )
        .is_some()
    );
    assert!(
        safe_https("https://randomfox.ca/images/54.jpg", Animal::Fox.hosts())
            .is_some()
    );
    assert!(
        safe_https("https://random-d.uk/api/557.jpg", Animal::Duck.hosts())
            .is_some()
    );
    assert_eq!(
        safe_https("https://images.dog.ceo", DOG).as_deref(),
        Some("https://images.dog.ceo")
    );
}

#[test]
fn rejects_unsafe_urls() {
    let rejected = [
        "http://images.dog.ceo/a.jpg",
        "https://example.com/a.jpg",
        "https://images.dog.ceo.evil.com/a.jpg",
        "https://user@images.dog.ceo/a.jpg",
        "https://images.dog.ceo:8443/a.jpg",
        "https://images.dog.ceo/a b.jpg",
        "https://images.dog.ceo/a).jpg",
        "https://images.dog.ceo/é.jpg",
        "https://images.dog.ceo/a\n.jpg",
    ];
    for url in rejected {
        assert!(safe_https(url, DOG).is_none(), "{url}");
    }
    let long = format!("https://images.dog.ceo/{}", "a".repeat(MAX_URL_LEN));
    assert!(safe_https(&long, DOG).is_none());
}

#[test]
fn host_match_ignores_case() {
    assert!(safe_https("https://IMAGES.dog.CEO/a.jpg", DOG).is_some());
}

#[test]
fn upgrades_plain_http() {
    assert_eq!(
        upgrade_http("http://random-d.uk/a.jpg"),
        "https://random-d.uk/a.jpg"
    );
    assert_eq!(
        upgrade_http("HTTP://random-d.uk/a.jpg"),
        "https://random-d.uk/a.jpg"
    );
    assert_eq!(
        upgrade_http("https://random-d.uk/a.jpg"),
        "https://random-d.uk/a.jpg"
    );
    assert_eq!(upgrade_http("ftp://x"), "ftp://x");
    assert_eq!(upgrade_http("é"), "é");
}
