use marketplace::flags::{Flag, scan};

#[test]
fn each_topic_is_found() {
    for (text, flag) in [
        ("I only take F&F", Flag::FriendsAndFamily),
        ("paypal f & f?", Flag::FriendsAndFamily),
        ("send as friends and family", Flag::FriendsAndFamily),
        ("Can you do FnF", Flag::FriendsAndFamily),
        ("bitcoin is fine", Flag::Crypto),
        ("USDT ok?", Flag::Crypto),
        ("I pay with gift cards", Flag::GiftCard),
        ("this is a SCAM!!", Flag::Scam),
        ("he scammed me", Flag::Scam),
        ("add me on Telegram", Flag::Telegram),
        ("https://t.me/someone", Flag::Telegram),
        ("What's app? whatsapp", Flag::WhatsApp),
        ("wa.me/123", Flag::WhatsApp),
        ("I use Signal", Flag::Signal),
        ("Write me on signal", Flag::Signal),
        ("add me on whats app", Flag::WhatsApp),
        ("family and friends only", Flag::FriendsAndFamily),
    ] {
        assert_eq!(scan(text), [flag], "{text}");
    }
}

#[test]
fn a_refusal_is_not_a_flag() {
    for text in [
        "No F&F",
        "no crypto",
        "I'm not a scammer",
        "never ever use gift cards",
        "without any telegram",
        "Don't worry, not on whatsapp",
        "No F&F or crypto",
        "I don't take F&F",
        "I won't do gift cards",
    ] {
        assert_eq!(scan(text), [], "{text}");
    }
}

#[test]
fn a_refusal_only_covers_what_follows_it_closely() {
    assert_eq!(scan("No. F&F only"), [Flag::FriendsAndFamily]);
    assert_eq!(scan("not today, but later I take crypto"), [Flag::Crypto]);
    assert_eq!(scan("no crypto\ncrypto"), [Flag::Crypto]);
    assert_eq!(scan("no F&F. scam? F&F"), [Flag::Scam, Flag::FriendsAndFamily]);
}

#[test]
fn hardware_talk_is_left_alone() {
    for text in [
        "the scampi",
        "eth0 and 2.5G eth",
        "signals",
        "DM me",
        "",
        "the card loses signal",
        "HDMI signal is fine",
        "Was it used for crypto mining?",
    ] {
        assert_eq!(scan(text), [], "{text}");
    }
}

#[test]
fn addresses_and_numbers_are_flagged_even_after_a_no() {
    assert_eq!(scan("no: me@example.com"), [Flag::Email]);
    assert_eq!(scan("+49 151 23456789"), [Flag::Phone]);
}

#[test]
fn only_an_address_removes_the_message() {
    assert!(Flag::Email.removes());
    assert!(!Flag::Phone.removes());
    assert!(!Flag::Scam.removes());
}
