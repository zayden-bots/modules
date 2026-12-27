use marketplace::contact::{has_email, has_phone, may_have_phone, redact};

#[test]
fn addresses_are_found() {
    for text in [
        "me@example.com",
        "write to first.last+tag@mail.example.co.uk.",
        "(jörg@example.de)",
    ] {
        assert!(has_email(text), "{text}");
    }
}

#[test]
fn other_uses_of_an_at_sign_are_not_addresses() {
    for text in
        ["2 x 16 GB @ 3200", "@everyone", "5.2GHz@1.3V", "me@localhost", "a@b.1"]
    {
        assert!(!has_email(text), "{text}");
    }
}

#[test]
fn phone_numbers_are_found() {
    for text in [
        "+49 151 23456789",
        "call +1 (555) 123-4567 now",
        "(555) 123-4567",
        "555-123-4567",
        "0151 23456789",
        "07700 900123",
        "+44 (0)7700 900123",
        "+49 (151) 23456789",
        "+7 (912) 345-67-89",
        "0151/23456789",
        "0049 151 23456789",
        "06 12 34 56 78",
        "06-12345678",
        "02 1234 5678",
        "+49\u{a0}151\u{a0}23456789",
        "+49 151\u{2011}23456789",
        "+1 555 123 4567 - 120 EUR",
    ] {
        assert!(has_phone(text), "{text}");
    }
}

#[test]
fn hardware_does_not_read_as_a_phone_number() {
    for text in [
        "RTX 3090 24GB",
        "Ryzen 9 5950X, 16 cores",
        "4x 16 GB DDR4 3200 CL16",
        "ST16000NM001G-2KK103",
        "Bought 2023-05-14 for 1200",
        "192.168.178.100",
        "1000 / 1500 / 2000 EUR",
        "10 000 hours",
        "Power on 43 215 h",
        "0 reallocated, 0 pending",
        "100-240V 50-60Hz",
        "250-500-1000GB SSDs",
        "250-500-1000 GB",
        "(250 500 1000 GB)",
        "5600X+3060 1200-1300 EUR",
        "CPU+16 300 - 350 EUR",
        "Bought 06.12.2023 80 hours",
        "06 2023 1200 EUR",
        "5 Reallocated_Sector_Ct 0x0033 100 100 010 Pre-fail Always - 0",
    ] {
        assert!(!has_phone(text), "{text}");
        assert!(!may_have_phone(text), "{text}");
    }
}

#[test]
fn a_part_number_is_only_a_maybe() {
    for text in
        ["P/N 8764019283", "S/N: 0123 4567 8901", "serial number 555-123-4567"]
    {
        assert!(!has_phone(text), "{text}");
        assert!(may_have_phone(text), "{text}");
    }
    assert!(has_phone("Phone number: 0151 23456789"));
}

#[test]
fn redacting_leaves_the_rest() {
    assert_eq!(
        redact("Mail me@example.com or call +49 151 23456789, ok?"),
        "Mail [email] or call [phone], ok?"
    );
    assert_eq!(redact("0151-23456789@example.com ö"), "[email] ö");
    assert_eq!(redact("2 x 16 GB, 80 €"), "2 x 16 GB, 80 €");
    assert_eq!(redact("(555) 123-4567.john@example.com!"), "[phone]!");
}
