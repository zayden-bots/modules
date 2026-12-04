use discover::FetchError;
use discover::animal::{self, Animal};

const DOG: &[u8] = include_bytes!("fixtures/animal_dog.json");
const CAT: &[u8] = include_bytes!("fixtures/animal_cat.json");
const FOX: &[u8] = include_bytes!("fixtures/animal_fox.json");
const DUCK: &[u8] = include_bytes!("fixtures/animal_duck.json");

#[test]
fn fixtures_yield_https_urls_on_their_hosts() {
    for (animal, body) in [
        (Animal::Dog, DOG),
        (Animal::Cat, CAT),
        (Animal::Fox, FOX),
        (Animal::Duck, DUCK),
    ] {
        let url = animal::parse(animal, body).unwrap();
        let host = animal.hosts().first().unwrap();
        assert!(url.starts_with(&format!("https://{host}/")), "{url}");
    }
    assert_eq!(
        animal::parse(Animal::Duck, DUCK).unwrap(),
        "https://random-d.uk/api/557.jpg"
    );
}

#[test]
fn rejects_bad_responses() {
    let error = br#"{"message":"https://images.dog.ceo/a.jpg","status":"error"}"#;
    assert!(animal::parse(Animal::Dog, error).is_err());

    let relative = br#"{"url":"/cat/abc"}"#;
    assert!(matches!(
        animal::parse(Animal::Cat, relative),
        Err(FetchError::BadUrl("cataas.com"))
    ));

    let elsewhere = br#"{"image":"https://example.com/a.jpg"}"#;
    assert!(matches!(
        animal::parse(Animal::Fox, elsewhere),
        Err(FetchError::BadUrl("randomfox.ca"))
    ));

    let plain = br#"{"url":"http://cataas.com/cat/abc"}"#;
    assert!(matches!(animal::parse(Animal::Cat, plain), Err(FetchError::BadUrl(_))));

    assert!(matches!(animal::parse(Animal::Dog, b"{}"), Err(FetchError::Json(_))));
}

#[test]
fn choices_round_trip() {
    for animal in Animal::ALL {
        assert_eq!(Animal::from_choice(animal.choice()), Some(animal));
    }
    assert_eq!(Animal::from_choice("cow"), None);
}
