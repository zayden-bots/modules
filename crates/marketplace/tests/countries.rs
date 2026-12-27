use std::collections::BTreeSet;

use marketplace::countries::{COUNTRIES, Region, by_code, find};

#[test]
fn codes_are_unique_and_two_capital_letters() {
    let codes: BTreeSet<&str> = COUNTRIES.iter().map(|c| c.code.as_str()).collect();

    assert_eq!(codes.len(), COUNTRIES.len());
    assert!(
        codes
            .iter()
            .all(|code| code.len() == 2
                && code.chars().all(|c| c.is_ascii_uppercase()))
    );
}

#[test]
fn every_country_is_found_by_its_code_and_its_name() {
    for country in COUNTRIES.iter() {
        assert_eq!(find(&country.code), Some(country));
        assert_eq!(find(country.name), Some(country));
        assert_eq!(by_code(&country.code), Some(country));
    }
}

#[test]
fn common_ways_to_write_a_country_are_known() {
    for (input, code) in [
        ("UK", "GB"),
        ("u.k.", "GB"),
        ("England", "GB"),
        ("USA", "US"),
        ("U.S.A.", "US"),
        ("the United States", "US"),
        ("  germany ", "DE"),
        ("Deutschland", "DE"),
        ("The Netherlands", "NL"),
        ("czech republic", "CZ"),
        ("cote divoire", "CI"),
        ("Guinea Bissau", "GW"),
        ("Türkiye", "TR"),
        ("turkey", "TR"),
        ("Bosnia & Herzegovina", "BA"),
        ("St. Lucia", "LC"),
        ("Holland", "NL"),
        ("Korea", "KR"),
        ("Republic of Korea", "KR"),
        ("Northern Ireland", "GB"),
        ("UAE", "AE"),
        ("DEU", "DE"),
        ("Kosovo", "XK"),
    ] {
        assert_eq!(find(input).map(|c| c.code.as_str()), Some(code), "{input}");
    }
}

#[test]
fn a_place_with_more_than_the_country_is_refused() {
    for input in ["San Francisco, CA", "Berlin", "EU", "worldwide", "", "D"] {
        assert_eq!(find(input), None, "{input}");
    }
}

#[test]
fn every_region_has_a_country() {
    for region in Region::ALL {
        assert!(COUNTRIES.iter().any(|c| c.region == region), "{region:?}");
    }
}

#[test]
fn names_read_like_names() {
    for (code, name) in [
        ("DE", "Germany"),
        ("GB", "United Kingdom"),
        ("IR", "Iran"),
        ("KR", "South Korea"),
        ("TW", "Taiwan"),
        ("VE", "Venezuela"),
    ] {
        assert_eq!(by_code(code).map(|c| c.name), Some(name));
    }
    for country in COUNTRIES.iter() {
        assert!(!country.name.ends_with(')'), "{}", country.name);
    }
}

#[test]
fn borderline_countries_have_the_expected_region() {
    for (code, region) in [
        ("AE", Region::MiddleEast),
        ("CY", Region::Europe),
        ("GE", Region::Asia),
        ("IR", Region::MiddleEast),
        ("MX", Region::LatinAmerica),
        ("TR", Region::MiddleEast),
        ("US", Region::NorthAmerica),
        ("XK", Region::Europe),
    ] {
        assert_eq!(by_code(code).map(|c| c.region), Some(region), "{code}");
    }
}
