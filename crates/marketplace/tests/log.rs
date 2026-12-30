use jiff::Timestamp;
use marketplace::countries::find;
use marketplace::drops::notice;
use marketplace::fields::{Kind, Payer, Terms};
use marketplace::log::{MarketEntry, changes, reused, thread_link};
use marketplace::media::Print;
use marketplace::store::{Behind, Listing, Side, Status, Trade, TradeStatus};
use marketplace::sweep::{Unfinished, unfinished};
use marketplace::sync::{answer_buttons, question};
use marketplace::{ids, renewal};
use serenity::all::{ThreadId, UserId};
use zayden_app::applications::Slot;
use zayden_core::mod_log::Entry;

const BOT: UserId = UserId::new(300);

fn listing(kind: Kind) -> Option<Listing> {
    Some(Listing {
        id: 1,
        guild: 1,
        slot: Slot::Zayden,
        application: 300,
        owner: 7,
        kind,
        status: Status::Open,
        thread: Some(50),
        item: "RTX *3090*".to_owned(),
        condition: "Good".to_owned(),
        price: "600 EUR".to_owned(),
        country: find("US")?,
        ships_to: Some("EU".to_owned()),
        terms: Some(Terms {
            payer: Payer::Buyer,
            local_pickup: false,
            has_drives: false,
        }),
    })
}

const fn trade(kind: Kind) -> Trade {
    Trade {
        id: 12,
        guild: 1,
        slot: Slot::Zayden,
        listing: 1,
        kind,
        owner: 7,
        partner: 8,
        named_by: Side::Owner,
        status: TradeStatus::Waiting,
        confirm_by: Timestamp::UNIX_EPOCH,
    }
}

fn description(entry: &Entry) -> Option<String> {
    let post = serde_json::to_value(entry.post().to_message()).ok()?;
    post.pointer("/embeds/0/description")?.as_str().map(ToOwned::to_owned)
}

/// A thread made `minutes` before `now`.
fn thread(now: Timestamp, minutes: i64) -> Option<ThreadId> {
    let made = now.as_millisecond() - minutes * 60_000 - 1_420_070_400_000;
    Some(ThreadId::new(u64::try_from(made).ok()? << 22))
}

#[test]
fn an_edit_shows_only_what_changed() {
    let old = listing(Kind::Sell).unwrap();
    let mut new = old.clone();
    new.price = "500 EUR".to_owned();
    new.terms = new.terms.map(|terms| Terms { local_pickup: true, ..terms });

    let text = changes(&old, &new);

    assert!(text.contains("600 EUR") && text.contains("500 EUR"), "{text}");
    assert!(text.contains("local pickup"), "{text}");
    assert!(!text.contains("Good"), "{text}");
    assert_eq!(changes(&old, &old), "");
}

#[test]
fn a_long_entry_fits_in_an_embed() {
    let entry = Entry::new("Report")
        .member("From", 8)
        .listing(&listing(Kind::Sell).unwrap())
        .quote(&"*".repeat(5000));

    let post = serde_json::to_value(entry.post().to_message()).unwrap();
    let text = post["embeds"][0]["description"].as_str().unwrap();

    assert!(text.chars().count() <= 4096);
    assert!(text.contains("<@8>"));
    assert!(text.contains(&thread_link(1, 50)));
}

#[test]
fn the_question_says_who_did_what() {
    let ask = |kind| question(&listing(kind).unwrap(), &trade(kind));

    assert!(ask(Kind::Sell).contains("<@7> says they sold you"));
    assert!(ask(Kind::Sell).contains("only after it has arrived"));
    assert!(ask(Kind::Trade).contains("only after your side has arrived"));
    assert!(ask(Kind::Buy).contains("bought **RTX \\*3090\\*** from you"));
}

#[test]
fn the_owner_is_asked_about_what_the_partner_says() {
    let ask = |kind| {
        let trade = Trade { named_by: Side::Partner, ..trade(kind) };
        question(&listing(kind).unwrap(), &trade)
    };

    assert!(ask(Kind::Sell).contains("<@8> says they bought"));
    assert!(ask(Kind::Trade).contains("<@8> says they traded with you"));
    assert!(ask(Kind::Buy).contains("<@8> says they sold you"));
    assert!(ask(Kind::Buy).contains("only after it has arrived"));
}

#[test]
fn the_answers_carry_the_trade() {
    let ids = |named_by| {
        let trade = Trade { named_by, ..trade(Kind::Sell) };
        let buttons = serde_json::to_value(answer_buttons(&trade)).unwrap();
        let ids = buttons.as_array().unwrap().iter();
        ids.map(|it| it["custom_id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };

    assert_eq!(ids(Side::Owner), ["market_confirm:12", "market_not_me:12"]);
    assert_eq!(ids(Side::Partner), [
        "market_confirm:12:all",
        "market_confirm:12",
        "market_not_me:12",
    ]);
    assert_eq!(ids::number("market_confirm:12:all"), Some(12));
}

#[test]
fn a_file_seen_elsewhere_is_logged_with_the_other_post() {
    let new = listing(Kind::Sell).unwrap();
    let other = Listing { id: 2, owner: 8, thread: Some(60), ..new.clone() };
    let print = Print { name: "card.mp4".to_owned(), hash: vec![1] };

    assert_eq!(reused(&new, std::slice::from_ref(&print), &[]), None);
    let entry = reused(&new, &[print], &[(vec![1], other)]).unwrap();

    let text = description(&entry).unwrap();
    assert!(text.contains("card.mp4"), "{text}");
    assert!(text.contains(&thread_link(1, 60)), "{text}");
    assert!(text.contains("<@8>"), "{text}");
}

#[test]
fn an_address_in_a_file_name_is_not_logged() {
    let new = listing(Kind::Sell).unwrap();
    let other = Listing { id: 2, owner: 8, thread: Some(60), ..new.clone() };
    let name = "scan of john.doe@example.com.png".to_owned();
    let print = Print { name, hash: vec![1] };

    let entry = reused(&new, &[print], &[(vec![1], other)]).unwrap();

    let text = description(&entry).unwrap();
    assert!(!text.contains("john.doe"), "{text}");
    assert!(!text.contains("example.com"), "{text}");
    assert!(text.contains("scan of"), "{text}");
}

#[test]
fn many_matches_with_long_names_fit_in_an_embed() {
    let new = Listing { item: "*".repeat(80), ..listing(Kind::Sell).unwrap() };
    let prints: Vec<_> =
        (0..10).map(|n| Print { name: "*".repeat(500), hash: vec![n] }).collect();
    let found: Vec<_> = (0..10)
        .map(|n| {
            let post = Listing {
                id: 2 + i64::from(n),
                owner: i64::MAX,
                thread: Some(i64::MAX),
                ..new.clone()
            };
            (vec![n], post)
        })
        .collect();

    let entry = reused(&new, &prints, &found).unwrap();

    let text = description(&entry).unwrap();
    assert!(text.chars().count() <= 4096, "{}", text.chars().count());
    assert!(text.contains(&thread_link(new.guild, i64::MAX)), "{text}");
}

#[test]
fn the_renewal_question_fits_the_kind_of_post() {
    let ask =
        |kind| renewal::question(&listing(kind).unwrap(), Timestamp::UNIX_EPOCH);
    let (sell, buy) = (ask(Kind::Sell), ask(Kind::Buy));

    assert!(sell.contains("Is **RTX \\*3090\\*** still available?"), "{sell}");
    assert!(buy.contains("Are you still looking for **RTX \\*3090\\***?"), "{buy}");
    assert!(sell.contains("<t:0:R>"), "{sell}");
}

#[test]
fn the_renew_button_carries_the_post() {
    let button = serde_json::to_value(renewal::renew_button(12)).unwrap();

    assert_eq!(ids::RENEW, "market_renew:");
    assert_eq!(button["custom_id"], "market_renew:12");
}

#[test]
fn a_price_notice_shows_both_prices_and_the_post() {
    let price = "500 EUR *firm*".to_owned();
    let listing = Listing { price, ..listing(Kind::Sell).unwrap() };
    let member = Behind { user: 8, price: "600 EUR _obo_".to_owned() };

    let text = notice(&listing, &member);

    assert!(text.contains("**RTX \\*3090\\***"), "{text}");
    assert!(text.contains("600 EUR \\_obo\\_"), "{text}");
    assert!(text.contains("500 EUR \\*firm\\*"), "{text}");
    assert!(text.contains(&thread_link(1, 50)), "{text}");
}

#[test]
fn the_longest_price_notice_fits_in_a_message() {
    let listing = Listing {
        guild: i64::MAX,
        thread: Some(i64::MAX),
        item: "*".repeat(80),
        price: "*".repeat(300),
        ..listing(Kind::Sell).unwrap()
    };
    let member = Behind { user: 8, price: "*".repeat(300) };

    let text = notice(&listing, &member);

    assert!(text.chars().count() <= 2000, "{}", text.chars().count());
    assert!(text.contains(&thread_link(i64::MAX, i64::MAX)), "{text}");
}

#[test]
fn only_a_recent_unknown_thread_of_the_bot_is_unfinished() {
    let now: Timestamp = "2026-12-27T12:00:00Z".parse().unwrap();
    let left = thread(now, 30).unwrap();
    let young = thread(now, 5).unwrap();
    let old = thread(now, 2 * 24 * 60).unwrap();
    let check =
        |thread, owner, known: &[i64]| unfinished(thread, owner, BOT, known, now);

    assert_eq!(check(left, BOT, &[]), Unfinished::Yes);
    assert_eq!(check(young, BOT, &[]), Unfinished::Maybe);
    assert_eq!(check(young, BOT, &[young.get().cast_signed()]), Unfinished::No);
    assert_eq!(check(left, BOT, &[left.get().cast_signed()]), Unfinished::No);
    assert_eq!(check(left, UserId::new(7), &[]), Unfinished::No);
    assert_eq!(check(old, BOT, &[]), Unfinished::No);
}
