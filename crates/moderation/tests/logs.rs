use moderation::logs::{LogFilter, LogsId, MAX_PAGE, PREFIX, may_turn_page, render};
use moderation::{InfractionKind, InfractionRow, REASON_MAX_CHARS};
use serde_json::Value;
use serenity::all::{Permissions, UserId};
use serenity::constants::EMBED_MAX_LENGTH;
use zayden_core::paginate::PAGE_SIZE;

const TARGET: UserId = UserId::new(7);
const OTHER: UserId = UserId::new(8);

const fn id(filter: LogFilter, page: u32) -> LogsId {
    LogsId { user: TARGET, filter, page }
}

fn row(id: i32) -> InfractionRow {
    InfractionRow {
        id,
        user_id: 7,
        username: "target".to_owned(),
        infraction_type: InfractionKind::Warn,
        moderator_id: 8,
        moderator_username: "moderator".to_owned(),
        points: 1,
        reason: "Spam".to_owned(),
    }
}

fn rendered(id: LogsId, rows: &[InfractionRow], has_next: bool) -> (Value, Value) {
    let (embed, components) =
        render("Logs for target".to_owned(), id, rows, has_next);
    (
        serde_json::to_value(embed).unwrap_or_default(),
        serde_json::to_value(components).unwrap_or_default(),
    )
}

#[test]
fn ids_round_trip_and_fit_discords_limit() {
    for filter in [LogFilter::Recent, LogFilter::All] {
        let id = LogsId { user: UserId::new(u64::MAX - 1), filter, page: MAX_PAGE };
        let text = id.to_string();

        assert!(text.starts_with(PREFIX));
        assert!(text.len() <= 100, "{} characters", text.len());
        assert_eq!(LogsId::parse(&text), Some(id));
    }
    assert_eq!(id(LogFilter::Recent, 2).to_string(), "modlogs:1:7:r:2");
    assert_eq!(id(LogFilter::All, 3).to_string(), "modlogs:1:7:a:3");
}

#[test]
fn malformed_ids_are_rejected() {
    let max_user = format!("modlogs:1:{}:r:1", u64::MAX);
    let above_max = format!("modlogs:1:7:r:{}", MAX_PAGE + 1);
    for input in [
        "",
        "modlogs:",
        "modlogs:2:7:r:1",
        "modlogs:1:7:r",
        "modlogs:1:7:r:1:1",
        "modlogs:1::r:1",
        "modlogs:1:0:r:1",
        "modlogs:1:07:r:1",
        "modlogs:1:+7:r:1",
        "modlogs:1:x:r:1",
        "modlogs:1:7:x:1",
        "modlogs:1:7:r:0",
        "modlogs:1:7:r:-1",
        max_user.as_str(),
        above_max.as_str(),
    ] {
        assert_eq!(LogsId::parse(input), None, "{input}");
    }
}

#[test]
fn only_moderators_and_whoever_ran_the_command_turn_pages() {
    let moderator = Some(Permissions::MODERATE_MEMBERS);
    let admin = Some(Permissions::ADMINISTRATOR);
    let member =
        Some(Permissions::SEND_MESSAGES.union(Permissions::MANAGE_MESSAGES));

    assert!(may_turn_page(OTHER, moderator, Some(TARGET)));
    assert!(may_turn_page(OTHER, admin, Some(TARGET)));
    assert!(may_turn_page(OTHER, member, Some(OTHER)));

    assert!(!may_turn_page(OTHER, member, Some(TARGET)));
    assert!(!may_turn_page(OTHER, member, None));
    assert!(!may_turn_page(OTHER, None, None));
}

#[test]
fn a_single_page_has_no_buttons() {
    let (embed, components) =
        rendered(id(LogFilter::Recent, 1), &[row(12), row(5)], false);

    assert_eq!(embed["title"], "Logs for target");
    assert_eq!(embed["footer"]["text"], "Page 1 · Last 6 months");
    assert_eq!(embed["fields"].as_array().map(Vec::len), Some(2));
    assert_eq!(embed["fields"][0]["name"], "Case #12");
    assert_eq!(
        embed["fields"][0]["value"],
        "**Type:** Warn\n**User:** (7) target\n**Moderator:** (8) moderator\n**Reason:** Spam"
    );
    assert_eq!(components.as_array().map(Vec::len), Some(0));
}

#[test]
fn buttons_lead_to_the_pages_on_either_side() {
    let buttons = |page, has_next| {
        let (_, components) =
            rendered(id(LogFilter::All, page), &[row(1)], has_next);
        let button = |index: usize| {
            let button = &components[0]["components"][index];
            (
                button["custom_id"].as_str().unwrap_or_default().to_owned(),
                button["disabled"].as_bool().unwrap_or_default(),
            )
        };
        [button(0), button(1)]
    };
    let to = |page: u32| id(LogFilter::All, page).to_string();

    assert_eq!(buttons(1, true), [(to(1), true), (to(2), false)]);
    assert_eq!(buttons(2, true), [(to(1), false), (to(3), false)]);
    assert_eq!(buttons(3, false), [(to(2), false), (to(4), true)]);
    assert!(buttons(MAX_PAGE, true)[1].1);
}

#[test]
fn a_page_that_emptied_keeps_the_way_back() {
    let (embed, components) = rendered(id(LogFilter::Recent, 2), &[], false);

    assert_eq!(embed["description"], "Nothing on this page.");
    assert_eq!(components[0]["components"][0]["custom_id"], "modlogs:1:7:r:1");
    assert_eq!(components[0]["components"][0]["disabled"], false);
}

#[test]
fn the_longest_page_fits_in_an_embed() {
    let rows: Vec<_> = (0..PAGE_SIZE)
        .map(|_| InfractionRow {
            id: i32::MAX,
            user_id: i64::MIN,
            username: "u".repeat(32),
            infraction_type: InfractionKind::SoftBan,
            moderator_id: i64::MIN,
            moderator_username: "m".repeat(32),
            points: i32::MAX,
            reason: "r".repeat(usize::from(REASON_MAX_CHARS)),
        })
        .collect();
    let title = format!("Logs for {}", "u".repeat(32));
    let (embed, _) = render(title, id(LogFilter::Recent, MAX_PAGE), &rows, true);
    let embed = serde_json::to_value(embed).unwrap();

    let chars = |node: &Value| node.as_str().unwrap_or_default().chars().count();
    let fields: usize = embed["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|field| chars(&field["name"]) + chars(&field["value"]))
        .sum();
    let total = fields + chars(&embed["title"]) + chars(&embed["footer"]["text"]);

    assert!(fields > 0);
    assert!(total <= EMBED_MAX_LENGTH, "{total} characters");
}
