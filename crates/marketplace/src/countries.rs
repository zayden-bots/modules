use std::sync::LazyLock;

use keshvar::{CountryIterator, Region as Continent, SubRegion};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Region {
    NorthAmerica,
    LatinAmerica,
    Europe,
    MiddleEast,
    Africa,
    Asia,
    Oceania,
}

impl Region {
    pub const ALL: [Self; 7] = [
        Self::NorthAmerica,
        Self::LatinAmerica,
        Self::Europe,
        Self::MiddleEast,
        Self::Africa,
        Self::Asia,
        Self::Oceania,
    ];

    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::NorthAmerica => "region:north_america",
            Self::LatinAmerica => "region:latin_america",
            Self::Europe => "region:europe",
            Self::MiddleEast => "region:middle_east",
            Self::Africa => "region:africa",
            Self::Asia => "region:asia",
            Self::Oceania => "region:oceania",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NorthAmerica => "North America",
            Self::LatinAmerica => "Latin America",
            Self::Europe => "Europe",
            Self::MiddleEast => "Middle East",
            Self::Africa => "Africa",
            Self::Asia => "Asia",
            Self::Oceania => "Oceania",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Country {
    /// ISO 3166-1 alpha-2, and `XK` for Kosovo, which has no ISO code.
    pub code: String,
    pub name: &'static str,
    pub region: Region,
    spellings: Vec<String>,
}

impl Country {
    fn new(
        code: String,
        name: &'static str,
        region: Region,
        others: &[&str],
    ) -> Self {
        let spellings = [code.as_str(), name]
            .iter()
            .chain(others)
            .chain(aliases(&code))
            .map(|spelling| normalised(spelling))
            .collect();
        Self { code, name, region, spellings }
    }

    /// `None` for the uninhabited places that belong to no region.
    fn from_iso(iso: &keshvar::Country) -> Option<Self> {
        let code = iso.alpha2().to_string();
        let name = display_name(&code, iso);
        let region = region(&code, iso)?;
        let alpha3 = iso.alpha3().to_string();
        let mut others =
            vec![alpha3.as_str(), iso.iso_short_name(), iso.iso_long_name()];
        others.extend(iso.unofficial_name_list());
        Some(Self::new(code, name, region, &others))
    }
}

pub static COUNTRIES: LazyLock<Vec<Country>> = LazyLock::new(|| {
    let kosovo = Country::new("XK".to_owned(), "Kosovo", Region::Europe, &[]);
    CountryIterator::new()
        .filter_map(|iso| Country::from_iso(&iso))
        .chain([kosovo])
        .collect()
});

fn display_name(code: &str, iso: &keshvar::Country) -> &'static str {
    let short = iso.iso_short_name();
    match code {
        "CD" => "DR Congo",
        "GB" => "United Kingdom",
        "KP" => "North Korea",
        "RU" => "Russia",
        "TW" => "Taiwan",
        "US" => "United States",
        "VI" => "U.S. Virgin Islands",
        "VN" => "Vietnam",
        // ISO writes some names for an index, such as "Korea (Republic of)".
        _ if short.contains(['(', ',']) => {
            iso.unofficial_name_list().first().copied().unwrap_or(short)
        },
        _ => short,
    }
}

fn region(code: &str, iso: &keshvar::Country) -> Option<Region> {
    Some(match (code, iso.maybe_subregion(), iso.maybe_region()?) {
        ("CY", ..) | (_, _, Continent::Europe) => Region::Europe,
        ("AM" | "AZ" | "GE", ..) => Region::Asia,
        ("IR", ..) | (_, Some(SubRegion::WesternAsia), _) => Region::MiddleEast,
        (_, Some(SubRegion::NorthernAmerica), _) => Region::NorthAmerica,
        (_, _, Continent::Americas) => Region::LatinAmerica,
        (_, _, Continent::Africa) => Region::Africa,
        (_, _, Continent::Asia) => Region::Asia,
        (_, _, Continent::Oceania) => Region::Oceania,
        (_, _, Continent::Antarctica) => return None,
    })
}

/// English spellings that `keshvar` doesn't list.
fn aliases(code: &str) -> &'static [&'static str] {
    match code {
        "AE" => &["UAE", "Emirates"],
        "BA" => &["Bosnia"],
        "CD" => &["DRC"],
        "CZ" => &["Czech"],
        "DE" => &["GER"],
        "GB" => &["Britain", "Scotland", "Wales", "Northern Ireland"],
        "IE" => &["Republic of Ireland"],
        "KR" => &["Korea"],
        "NL" => &["Holland"],
        "TT" => &["Trinidad"],
        "US" => &["America"],
        "VA" => &["Vatican"],
        _ => &[],
    }
}

fn normalised(text: &str) -> String {
    let letters: String = text
        .replace('&', " and ")
        .replace('-', " ")
        .nfd()
        .filter(|c| !is_combining_mark(*c) && !matches!(c, '.' | '\'' | '’'))
        .flat_map(char::to_lowercase)
        .collect();
    let words: Vec<&str> = letters
        .split_whitespace()
        .map(|word| if word == "st" { "saint" } else { word })
        .collect();
    let words = words.join(" ");
    words.strip_prefix("the ").map(ToOwned::to_owned).unwrap_or(words)
}

#[must_use]
pub fn find(input: &str) -> Option<&'static Country> {
    let wanted = normalised(input);
    COUNTRIES.iter().find(|country| country.spellings.contains(&wanted))
}

#[must_use]
pub fn by_code(code: &str) -> Option<&'static Country> {
    COUNTRIES.iter().find(|country| country.code == code)
}
