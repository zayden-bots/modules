use serde_json::Value;
use serenity::all::{GuildId, ThreadId, UserId};
use ticket::log::TicketRef;
use zayden_core::mod_log::Entry;

const LINK: &str = "https://discord.com/channels/10/20";

const fn ticket(name: Option<&str>) -> TicketRef<'_> {
    TicketRef {
        guild: GuildId::new(10),
        thread: ThreadId::new(20),
        name,
        opener: Some(UserId::new(7)),
    }
}

fn text(entry: &Entry) -> Option<(String, String)> {
    let post = serde_json::to_value(entry.post().to_message()).ok()?;
    let part = |name| {
        post.pointer("/embeds/0")?
            .get(name)
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    };
    Some((part("title")?, part("description")?))
}

#[test]
fn the_name_loses_its_state_prefix_and_is_escaped() {
    let entry = ticket(Some("[Solved] - 1 - some_name - *help*")).entry("Ticket");

    let (title, text) = text(&entry).unwrap();

    assert_eq!(title, "Ticket");
    assert_eq!(
        text,
        format!(
            "**Ticket:** [1 - some\\_name - \\*help\\*]({LINK})\n\
             **Opened by:** <@7> (`7`)"
        )
    );
}

#[test]
fn a_ticket_without_a_name_is_the_bare_link() {
    for name in [None, Some("[Closed] - ")] {
        let (_title, text) = text(&ticket(name).entry("Ticket")).unwrap();

        assert_eq!(text, format!("**Ticket:** {LINK}\n**Opened by:** <@7> (`7`)"));
    }
}

#[test]
fn an_unknown_opener_is_left_out() {
    let entry = TicketRef { opener: None, ..ticket(Some("help")) }.entry("Ticket");

    let (_title, text) = text(&entry).unwrap();

    assert_eq!(text, format!("**Ticket:** [help]({LINK})"));
}
