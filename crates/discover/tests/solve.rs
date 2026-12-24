use discover::chess;
use discover::fen::UciMove;
use discover::solve::{Answer, Line};

const FIXTURE: &[u8] = include_bytes!("fixtures/lichess_daily.json");

fn line(fen: &str, solution: &[&str]) -> Option<Line> {
    let moves: Option<Vec<_>> =
        solution.iter().map(|mv| UciMove::parse(mv)).collect();
    Line::new(fen, &moves?)
}

fn daily() -> Option<Line> {
    chess::parse_daily(FIXTURE).ok().map(|puzzle| puzzle.line)
}

fn assert_all(line: &Line, texts: &[&str], expected: Answer) {
    for text in texts {
        assert_eq!(line.check(text), expected, "{text}");
    }
}

#[test]
fn own_moves_in_san_or_uci() {
    assert_all(
        &daily().unwrap(),
        &[
            "Bxc6+ Qxf7+ Rd1",
            "b7c6 f3f7 a1d1",
            "Bxc6 f3f7 Rd1",
            "  Bc6,  Qf7\nRad1 ",
            "Bb7xc6+! Qf3-f7+ Ra1-d1",
        ],
        Answer::Right,
    );
}

#[test]
fn the_full_line_of_both_sides() {
    let line = daily().unwrap();
    assert_all(
        &line,
        &["Bxc6+ Nxc6 Qxf7+ Kd7 Rd1", "b7c6 e5c6 f3f7 e8d7 a1d1"],
        Answer::Right,
    );
    assert_eq!(line.check("Bxc6+ Nd7 Qxf7+ Kd7 Rd1"), Answer::Wrong);
}

#[test]
fn san_is_read_leniently() {
    assert_all(
        &daily().unwrap(),
        &["BC6 QF7 RD1", "BXC6 qxf7 rd1", "Bc6# Qf7 Rd1+"],
        Answer::Right,
    );
}

#[test]
fn a_capital_b_is_the_bishop_and_a_small_b_the_file() {
    let fen = "4k3/8/2n5/1P6/4B3/8/8/4K3 w - - 0 1";
    let pawn = line(fen, &["b5c6"]).unwrap();
    assert_all(&pawn, &["bxc6", "bc6", "bXC6", "b5c6"], Answer::Right);
    assert_all(&pawn, &["Bxc6", "BC6"], Answer::Wrong);

    let bishop = line(fen, &["e4c6"]).unwrap();
    assert_all(&bishop, &["Bxc6+", "Bc6", "BXC6", "B4c6", "Bexc6"], Answer::Right);
    assert_all(&bishop, &["bxc6", "bc6"], Answer::Wrong);
}

#[test]
fn a_lone_square_is_a_pawn_move() {
    let line = line("4k3/8/8/8/8/1P6/8/2B1K3 w - - 0 1", &["b3b4"]).unwrap();
    assert_all(&line, &["b4", "B4", "b3-b4"], Answer::Right);
}

#[test]
fn nothing_about_later_moves_is_told_apart() {
    assert_all(
        &daily().unwrap(),
        &[
            "Bxc6+",
            "Bxc6+ Qxf7+",
            "Bxc6+ Qxf7+ Rf2",
            "Bxc6+ Qxf7+ O-O-O",
            // Impossible after the right first move, and after a wrong one.
            "Bxc6+ Qa8 Rd1",
            "Bc8 Qa8 Rd1",
            "Bxc6+ Qxf7+ Rd1 Rd2",
            "Bc8",
        ],
        Answer::Wrong,
    );
}

#[test]
fn unreadable_text() {
    assert_all(
        &daily().unwrap(),
        &[
            "",
            "  , ",
            "take the pawn",
            "Bxc6+ and then Qxf7",
            "Bz9",
            "1.",
            "Bb",
            "x",
        ],
        Answer::Unreadable,
    );
}

#[test]
fn a_first_move_that_the_position_rules_out() {
    assert_all(
        &daily().unwrap(),
        &["Bxc7 Qxf7+ Rd1", "e4", "e2e4", "O-O"],
        Answer::Impossible,
    );
}

#[test]
fn a_first_move_that_fits_two_pieces() {
    let fen = "4k3/8/8/8/8/5N2/8/1N2K3 w - - 0 1";
    let first = line(fen, &["b1d2"]).unwrap();
    assert_eq!(first.check("Nd2"), Answer::Ambiguous);
    assert_all(&first, &["Nbd2", "N1d2", "Nb1d2", "b1d2"], Answer::Right);
    assert_eq!(first.check("Nfd2"), Answer::Wrong);

    let later = line(fen, &["e1e2", "e8e7", "b1d2"]).unwrap();
    assert_eq!(later.check("Ke2 Nd2"), Answer::Right);
    assert_eq!(later.check("Ke2 Nfd2"), Answer::Wrong);
}

#[test]
fn castling() {
    let fen = "4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1";
    let short = line(fen, &["e1g1"]).unwrap();
    assert_all(&short, &["O-O", "0-0", "o-o+", "e1g1", "Kg1"], Answer::Right);
    assert_all(&short, &["O-O-O", "e1c1"], Answer::Wrong);
    assert!(line(fen, &["e1h1"]) == Some(short));

    let long = line(fen, &["e1c1"]).unwrap();
    assert_all(&long, &["O-O-O", "0-0-0", "e1c1"], Answer::Right);
}

#[test]
fn promotion_means_a_queen_unless_named() {
    let fen = "8/P6k/8/8/8/8/8/K7 w - - 0 1";
    let queen = line(fen, &["a7a8q"]).unwrap();
    assert_all(&queen, &["a8=Q", "a8Q", "a8=q", "a8", "a7a8q", "A8"], Answer::Right);
    assert_all(&queen, &["a8=N", "a7a8r"], Answer::Wrong);

    let knight = line(fen, &["a7a8n"]).unwrap();
    assert_all(&knight, &["a8=N", "a8n"], Answer::Right);
    assert_all(&knight, &["a8", "a8=Q"], Answer::Wrong);
}

#[test]
fn en_passant() {
    let line = line("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", &["e5d6"]).unwrap();
    assert_all(&line, &["exd6", "ed6", "e5d6"], Answer::Right);
    assert_eq!(line.check("e6"), Answer::Wrong);
}

#[test]
fn any_mate_ends_the_puzzle() {
    let one = line("7k/5Q2/6K1/8/8/8/8/8 w - - 0 1", &["f7g7"]).unwrap();
    assert_all(&one, &["Qg7#", "Qh7", "Qf8", "f7e8"], Answer::Right);
    assert_all(&one, &["Qg8", "Qf1"], Answer::Wrong);

    let fen = "7k/8/5QK1/8/8/8/8/8 b - - 0 1";
    let two = line(fen, &["h8g8", "f6g7"]).unwrap();
    assert_eq!(two.check("Kg8 Qg7#"), Answer::Right);
}

#[test]
fn an_earlier_check_is_not_an_alternative() {
    let line = daily().unwrap();
    assert_eq!(line.check("Bxc6+ Bxd7+ Rd1"), Answer::Wrong);
}

#[test]
fn an_illegal_solution_is_refused() {
    let fen = "4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1";
    assert!(line(fen, &["a1b3"]).is_none());
    assert!(line(fen, &["e1g1", "e8e6"]).is_none());
    assert!(line("not a fen", &["e1g1"]).is_none());
}

#[test]
fn odd_move_clocks_do_not_matter() {
    let fen = "4k3/8/8/8/8/8/8/R3K2R w KQ - 173 0";
    assert!(line(fen, &["e1g1"]).is_some());
}
