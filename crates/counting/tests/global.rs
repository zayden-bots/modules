use counting::global::{GlobalStatus, display_safe, render_global};
use counting::leaderboard::{Board, Period};
use serde_json::Value;

#[test]
fn status_flags_take_precedence_over_unlisted() {
    let cases = [
        (false, false, true, GlobalStatus::Ranked),
        (false, false, false, GlobalStatus::Unlisted),
        (true, false, true, GlobalStatus::Solo),
        (true, false, false, GlobalStatus::Solo),
        (false, true, true, GlobalStatus::NoFail),
        (false, true, false, GlobalStatus::NoFail),
        (true, true, true, GlobalStatus::SoloNoFail),
        (true, true, false, GlobalStatus::SoloNoFail),
    ];
    for (solo, no_fail, listed, want) in cases {
        assert_eq!(GlobalStatus::of(solo, no_fail, listed), want);
    }
}

#[test]
fn status_labels() {
    assert_eq!(GlobalStatus::Ranked.label(), "Ranked on global boards");
    assert_eq!(
        GlobalStatus::Solo.label(),
        "Not ranked: solo run (consecutive is 0)"
    );
    assert_eq!(
        GlobalStatus::NoFail.label(),
        "Not ranked: no-fail run (checkpoints or a set count)"
    );
    assert_eq!(GlobalStatus::SoloNoFail.label(), "Not ranked: solo and no-fail run");
    assert_eq!(GlobalStatus::Unlisted.label(), "Hidden from global channel boards");
}

#[test]
fn display_safe_escapes_markdown() {
    assert_eq!(
        display_safe(r"a*b_c~d`e|f>g<h#i[j]k(l)m-n\o"),
        r"a\*b\_c\~d\`e\|f\>g\<h\#i\[j\]k\(l\)m\-n\\o"
    );
}

#[test]
fn display_safe_defuses_mentions() {
    assert_eq!(display_safe("@everyone"), "@\u{200B}everyone");
}

#[test]
fn display_safe_drops_control_characters_and_trims() {
    assert_eq!(display_safe("  a\nb\u{0}c\t "), "abc");
}

#[test]
fn display_safe_truncates_on_a_character_boundary() {
    let long = "a".repeat(40);
    assert_eq!(display_safe(&long), format!("{}…", "a".repeat(32)));
    assert_eq!(display_safe(&"a".repeat(32)), "a".repeat(32));
    let wide = "é".repeat(40);
    assert_eq!(display_safe(&wide), format!("{}…", "é".repeat(32)));
    let emoji = "😀".repeat(33);
    assert_eq!(display_safe(&emoji), format!("{}…", "😀".repeat(32)));
}

#[test]
fn display_safe_falls_back_when_empty() {
    assert_eq!(display_safe(""), "Unknown");
    assert_eq!(display_safe(" \n\u{7} "), "Unknown");
}

fn lines(n: usize) -> Vec<(String, i64, bool)> {
    (0..n)
        .map(|i| (format!("name{i}"), i64::try_from(100 - i).unwrap_or(0), i == 0))
        .collect()
}

fn render(
    board: Board,
    period: Period,
    page: u32,
    data: &[(String, i64, bool)],
    has_next: bool,
) -> Result<(Value, Value), serde_json::Error> {
    let (embed, components) = render_global(board, period, page, data, has_next);
    Ok((serde_json::to_value(embed)?, serde_json::to_value(components)?))
}

#[test]
fn render_lists_medals_positions_and_live_marker() {
    let (embed, _) = render(Board::High, Period::All, 1, &lines(4), true).unwrap();
    assert_eq!(embed["title"], "🌍 High scores · Global");
    assert_eq!(
        embed["description"],
        "🥇 name0 — 100 (live)\n🥈 name1 — 99\n🥉 name2 — 98\n#4 name3 — 97"
    );
    assert_eq!(
        embed["footer"]["text"],
        "Page 1 · Solo and no-fail runs are not ranked"
    );
}

#[test]
fn live_marker_only_shows_on_the_high_board() {
    let (embed, _) =
        render(Board::Total, Period::Month, 2, &lines(2), false).unwrap();
    assert_eq!(embed["title"], "🌍 Total counts · Global · This month");
    let description = embed["description"].as_str().unwrap();
    assert!(description.starts_with("#11 name0 — 100\n#12 name1 — 99"));
    assert!(!description.contains("(live)"));
}

#[test]
fn render_empty_page_text() {
    let (embed, _) = render(Board::Users, Period::All, 1, &[], false).unwrap();
    assert_eq!(embed["description"], "No ranked counts yet.");
}

fn buttons(components: &Value) -> Option<Vec<(String, bool)>> {
    components
        .pointer("/0/components")?
        .as_array()?
        .iter()
        .map(|b| {
            Some((
                b.get("custom_id")?.as_str()?.to_owned(),
                b.get("disabled").and_then(Value::as_bool).unwrap_or(false),
            ))
        })
        .collect()
}

#[test]
fn first_page_disables_previous() {
    let (_, components) =
        render(Board::Users, Period::All, 1, &lines(3), true).unwrap();
    assert_eq!(
        buttons(&components),
        Some(vec![
            ("counting:glb:u:a:1:p".to_owned(), true),
            ("counting:glb:u:a:2:n".to_owned(), false),
        ])
    );
}

#[test]
fn last_page_disables_next() {
    let (_, components) =
        render(Board::Current, Period::Month, 3, &lines(3), false).unwrap();
    assert_eq!(
        buttons(&components),
        Some(vec![
            ("counting:glb:c:m:2:p".to_owned(), false),
            ("counting:glb:c:m:4:n".to_owned(), true),
        ])
    );
}
