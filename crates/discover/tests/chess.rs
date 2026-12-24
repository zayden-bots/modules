use discover::chess::{self, DailyPuzzle};
use discover::fen::{Color, UciMove};
use discover::{FetchError, custom_id};
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("fixtures/lichess_daily.json");

fn variant(edit: impl FnOnce(&mut Value)) -> Result<DailyPuzzle, FetchError> {
    let mut value: Value = serde_json::from_slice(FIXTURE)?;
    if let Some(puzzle) = value.get_mut("puzzle") {
        edit(puzzle);
    }
    chess::parse_daily(&serde_json::to_vec(&value)?)
}

#[test]
fn parses_the_daily_fixture() {
    let puzzle = chess::parse_daily(FIXTURE).unwrap();
    assert_eq!(puzzle.id, "HEZam");
    assert_eq!(puzzle.rating, 1975);
    assert_eq!(puzzle.plays, 48956);
    assert_eq!(puzzle.position.turn, Color::White);
    assert_eq!(puzzle.solution.len(), 5);
    assert_eq!(puzzle.solution.first(), UciMove::parse("b7c6").as_ref());
    assert_eq!(puzzle.last_move, UciMove::parse("d7e5"));
    assert!(puzzle.themes.contains(&"Attacking f2 f7".to_owned()));
    assert!(puzzle.themes.contains(&"Crushing".to_owned()));
}

#[test]
fn rejects_bad_variants() {
    assert!(matches!(
        variant(|p| p["fen"] =
            Value::from("3rkb1r/pB2pppp/8/4n3/3q4/2N2Q1P/PPP3P1/R3KR2 b Qk - 1 1")),
        Err(FetchError::Shape(_))
    ));
    assert!(variant(|p| p["id"] = Value::from("../x")).is_err());
    assert!(variant(|p| p["rating"] = Value::from(0)).is_err());
    assert!(variant(|p| p["solution"] = Value::Array(Vec::new())).is_err());
    assert!(variant(|p| p["solution"][1] = Value::from("zz99")).is_err());
    assert!(variant(|p| p["solution"][2] = Value::from("f3a8")).is_err());
}

#[test]
fn bad_last_move_is_dropped() {
    let puzzle = variant(|p| p["lastMove"] = Value::from("nope")).unwrap();
    assert_eq!(puzzle.last_move, None);
}

#[test]
fn theme_labels() {
    for (raw, label) in [
        ("mateIn2", Some("Mate in 2")),
        ("attackingF2F7", Some("Attacking f2 f7")),
        ("backRankMate", Some("Back rank mate")),
        ("crushing", Some("Crushing")),
        ("bad theme!", None),
        ("", None),
    ] {
        assert_eq!(chess::theme_label(raw).as_deref(), label, "{raw}");
    }
    assert_eq!(chess::theme_label(&"a".repeat(41)), None);
}

#[test]
fn solution_text_marks_solver_moves() {
    let puzzle = chess::parse_daily(FIXTURE).unwrap();
    assert_eq!(
        chess::solution_text(&puzzle),
        "Solution (UCI, your moves in bold): ||**b7c6** e5c6 **f3f7** e8d7 **a1d1**||"
    );
    assert_eq!(chess::puzzle_url("HEZam"), "https://lichess.org/training/HEZam");
}

#[test]
fn custom_id_round_trip() {
    let id = custom_id::solution("HEZam");
    assert_eq!(id, "discover:sol:HEZam");
    assert_eq!(custom_id::parse_solution(&id), Some("HEZam"));
    assert_eq!(custom_id::parse_solution("discover:sol:a/b"), None);
    let long = format!("discover:sol:{}", "a".repeat(17));
    assert_eq!(custom_id::parse_solution(&long), None);
    assert_eq!(custom_id::parse_solution("other:sol:abc"), None);
}

#[test]
fn solve_id_round_trip() {
    let id = custom_id::solve("HEZam");
    assert_eq!(id, "discover:solve:HEZam");
    assert_eq!(custom_id::parse_solve(&id), Some("HEZam"));
    assert_eq!(custom_id::parse_solution(&id), None);
    assert_eq!(custom_id::parse_solve("discover:sol:HEZam"), None);
    assert_eq!(custom_id::parse_solve("discover:solve:a/b"), None);
}

#[test]
fn nothing_public_holds_the_solution() {
    let puzzle = chess::parse_daily(FIXTURE).unwrap();
    let shown = [
        serde_json::to_string(&chess::embed(&puzzle)).unwrap(),
        serde_json::to_string(&chess::components(&puzzle)).unwrap(),
        serde_json::to_string(&chess::solve_form(&puzzle.id, false)).unwrap(),
        format!("{puzzle:?}"),
    ];
    for text in shown {
        for mv in &puzzle.solution {
            assert!(!text.contains(&mv.to_string()), "{mv} in {text}");
        }
        for san in ["Bxc6", "Qxf7", "Rd1"] {
            assert!(!text.contains(san), "{san} in {text}");
        }
    }
}

#[test]
fn the_buttons_carry_only_the_puzzle_id() {
    let puzzle = chess::parse_daily(FIXTURE).unwrap();
    let json = serde_json::to_value(chess::components(&puzzle)).unwrap();
    let ids: Vec<&str> = json[0]["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|button| button["custom_id"].as_str())
        .collect();
    assert_eq!(ids, ["discover:solve:HEZam", "discover:sol:HEZam"]);
}

#[test]
fn the_form_is_the_same_for_every_puzzle() {
    let form = |id: &str| {
        serde_json::to_string(&chess::solve_form(id, false)).unwrap().replace(id, "")
    };
    assert_eq!(form("HEZam"), form("abc12"));
    let spoiled = serde_json::to_string(&chess::solve_form("HEZam", true)).unwrap();
    assert!(spoiled.contains(chess::SPOILED));
}
