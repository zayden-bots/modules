use marketplace::price::is_lower;

#[test]
fn a_lower_price_is_read_however_it_is_written() {
    for (new, old) in [
        ("500 EUR", "600 EUR"),
        ("€500", "€600"),
        ("500€", "600 euro"),
        ("EUR500", "EUR 600"),
        ("500 kr", "600 kr"),
    ] {
        assert!(is_lower(new, old), "{new} / {old}");
    }
}

#[test]
fn thousands_and_decimal_marks_are_told_apart() {
    for (new, old) in [
        ("1.100 EUR", "1.200 EUR"),
        ("1,100 USD", "$1,200"),
        ("1 100 EUR", "1 200 EUR"),
        ("1'100 CHF", "1'200 CHF"),
        ("99.50 EUR", "100 EUR"),
        ("1.099,50 EUR", "1.100 EUR"),
        ("950 EUR", "1.200,00 EUR"),
        ("550,- EUR", "600,- EUR"),
    ] {
        assert!(is_lower(new, old), "{new} / {old}");
    }
}

#[test]
fn words_and_numbers_in_names_do_not_hide_a_lower_price() {
    for (new, old) in [
        ("500 EUR, price drop!", "600 EUR"),
        ("16GB kit, 70 EUR", "16GB kit, 80 EUR"),
        ("RTX3090 for 500 EUR", "RTX3090 for 600 EUR"),
        ("500", "600"),
        ("500 obo", "600 obo"),
    ] {
        assert!(is_lower(new, old), "{new} / {old}");
    }
}

#[test]
fn a_price_that_is_not_below_is_not_lower() {
    for (new, old) in
        [("600 EUR", "600 EUR"), ("700 EUR", "600 EUR"), ("1.200 EUR", "1200 EUR")]
    {
        assert!(!is_lower(new, old), "{new} / {old}");
    }
}

#[test]
fn prices_in_different_currencies_are_not_compared() {
    for (new, old) in [
        ("500 USD", "600 EUR"),
        ("500", "600 EUR"),
        ("500 EUR or USD now", "600 EUR or USD"),
    ] {
        assert!(!is_lower(new, old), "{new} / {old}");
    }
}

#[test]
fn a_text_without_one_clear_number_is_not_compared() {
    for (new, old) in [
        ("500 or 450 EUR", "600 EUR"),
        ("400-500 EUR", "600 EUR"),
        ("10% off", "600 EUR"),
        ("ask me", "600 EUR"),
        ("12.10.2026", "600"),
        ("600", "12.10.2026"),
        ("0.450 EUR", "0.5 EUR"),
        ("0.5 EUR", "0.450 EUR"),
        ("", "600 EUR"),
        ("500 EUR", ""),
        ("99999999999999999999 EUR", "600 EUR"),
        ("500 EUR", "99999999999999999999 EUR"),
    ] {
        assert!(!is_lower(new, old), "{new} / {old}");
    }
}

#[test]
fn a_dollar_sign_belongs_to_the_country_before_it() {
    for (new, old) in [
        ("500 US$", "600 CA$"),
        ("500 A$", "600 USD"),
        ("HK$500", "$600"),
        ("500 HK$", "600 S$"),
        ("NZ$500", "AU$600"),
    ] {
        assert!(!is_lower(new, old), "{new} / {old}");
    }
    for (new, old) in [
        ("US$500", "600 USD"),
        ("CA$500", "C$600"),
        ("A$500", "600 AUD"),
        ("HK$500", "HK$600"),
        ("$500 CAD", "$600 CAD"),
    ] {
        assert!(is_lower(new, old), "{new} / {old}");
    }
}
