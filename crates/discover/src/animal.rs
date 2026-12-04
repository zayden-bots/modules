use serde::Deserialize;

use crate::error::FetchError;
use crate::links::{safe_https, upgrade_http};

pub const MAX_BODY: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animal {
    Dog,
    Cat,
    Fox,
    Duck,
}

impl Animal {
    pub const ALL: [Self; 4] = [Self::Dog, Self::Cat, Self::Fox, Self::Duck];

    #[must_use]
    pub fn from_choice(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|animal| animal.choice() == s)
    }

    #[must_use]
    pub const fn choice(self) -> &'static str {
        match self {
            Self::Dog => "dog",
            Self::Cat => "cat",
            Self::Fox => "fox",
            Self::Duck => "duck",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dog => "Dog",
            Self::Cat => "Cat",
            Self::Fox => "Fox",
            Self::Duck => "Duck",
        }
    }

    #[must_use]
    pub const fn endpoint(self) -> &'static str {
        match self {
            Self::Dog => "https://dog.ceo/api/breeds/image/random",
            Self::Cat => "https://cataas.com/cat?json=true",
            Self::Fox => "https://randomfox.ca/floof/",
            Self::Duck => "https://random-d.uk/api/v2/random",
        }
    }

    #[must_use]
    pub const fn provider(self) -> &'static str {
        match self {
            Self::Dog => "dog.ceo",
            Self::Cat => "cataas.com",
            Self::Fox => "randomfox.ca",
            Self::Duck => "random-d.uk",
        }
    }

    #[must_use]
    pub const fn hosts(self) -> &'static [&'static str] {
        match self {
            Self::Dog => &["images.dog.ceo"],
            Self::Cat => &["cataas.com"],
            Self::Fox => &["randomfox.ca"],
            Self::Duck => &["random-d.uk"],
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Dog => "Woof!",
            Self::Cat => "Meow!",
            Self::Fox => "Floof!",
            Self::Duck => "Quack!",
        }
    }
}

#[derive(Deserialize)]
struct DogResponse {
    message: String,
    status: String,
}

#[derive(Deserialize)]
struct UrlResponse {
    url: String,
}

#[derive(Deserialize)]
struct FoxResponse {
    image: String,
}

pub fn parse(animal: Animal, body: &[u8]) -> Result<String, FetchError> {
    let url = match animal {
        Animal::Dog => {
            let response: DogResponse = serde_json::from_slice(body)?;
            if response.status != "success" {
                return Err(FetchError::Shape("dog status"));
            }
            response.message
        },
        Animal::Cat => serde_json::from_slice::<UrlResponse>(body)?.url,
        Animal::Fox => serde_json::from_slice::<FoxResponse>(body)?.image,
        Animal::Duck => {
            let response: UrlResponse = serde_json::from_slice(body)?;
            upgrade_http(&response.url).into_owned()
        },
    };
    safe_https(&url, animal.hosts()).ok_or(FetchError::BadUrl(animal.provider()))
}
