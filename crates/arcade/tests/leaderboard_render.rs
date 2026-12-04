use arcade::Game;
use arcade::leaderboard::{line, render};
use arcade::scores::{Page, ScoreRow};

const fn row(user_id: i64) -> ScoreRow {
    ScoreRow { user_id, score: 12, best: 5 }
}

fn buttons(page_no: u32, has_next: bool) -> Vec<serde_json::Value> {
    let page = Page { rows: vec![row(1)], has_next };
    let (_, components) = render(Game::Pie, false, page_no, &page);
    let json = serde_json::to_value(components).unwrap_or_default();
    json.pointer("/0/components")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn disabled(button: &serde_json::Value) -> bool {
    button.get("disabled").and_then(serde_json::Value::as_bool) == Some(true)
}

#[test]
fn line_uses_medals_then_numbers() {
    assert_eq!(line(1, &row(7)), "🥇 <@7> — 12 pts (best 5)");
    assert!(line(2, &row(7)).starts_with("🥈 "));
    assert!(line(3, &row(7)).starts_with("🥉 "));
    assert!(line(4, &row(7)).starts_with("#4 "));
    assert!(line(25, &row(7)).starts_with("#25 "));
}

#[test]
fn prev_is_disabled_on_page_one() {
    let first = buttons(1, true);
    assert!(disabled(&first[0]));
    assert!(!disabled(&first[2]));
    let second = buttons(2, true);
    assert!(!disabled(&second[0]));
}

#[test]
fn next_is_disabled_without_more_pages() {
    let last = buttons(3, false);
    assert!(!disabled(&last[0]));
    assert!(disabled(&last[2]));
}

#[test]
fn render_numbers_rows_by_page() {
    let page = Page { rows: vec![row(1), row(2)], has_next: false };
    let (embed, _) = render(Game::Hangman, true, 2, &page);
    let json = serde_json::to_value(embed).unwrap();
    let description = json["description"].as_str().unwrap();
    assert!(description.starts_with("#11 <@1>"));
    assert!(description.contains("\n#12 <@2>"));
    assert!(json["title"].as_str().unwrap().contains("Global"));
    assert_eq!(json["footer"]["text"], "Page 2");

    let (empty, _) =
        render(Game::Hangman, false, 1, &Page { rows: Vec::new(), has_next: false });
    let json = serde_json::to_value(empty).unwrap();
    assert_eq!(json["description"], "No scores yet.");
}
