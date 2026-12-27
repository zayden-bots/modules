use jiff::Timestamp;
use marketplace::countries::find;
use marketplace::fields::{Kind, Payer, Terms};
use marketplace::ids;
use marketplace::log::{Entry, changes, thread_link};
use marketplace::store::{Listing, Status, Trade, TradeStatus};
use marketplace::sweep::{Unfinished, unfinished};
use marketplace::sync::{answer_buttons, question};
use serenity::all::{ThreadId, UserId};
use zayden_app::applications::Slot;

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
        status: TradeStatus::Waiting,
        confirm_by: Timestamp::UNIX_EPOCH,
    }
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
fn the_answers_carry_the_trade() {
    let buttons = serde_json::to_value(answer_buttons(12)).unwrap();

    assert_eq!(buttons[0]["custom_id"], format!("{}12", ids::CONFIRM));
    assert_eq!(buttons[1]["custom_id"], format!("{}12", ids::NOT_ME));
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
