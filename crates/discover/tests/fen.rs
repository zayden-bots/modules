use discover::FenError;
use discover::fen::{self, Color, Role, Square, UciMove};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const FIXTURE: &str = "3rkb1r/pB2pppp/8/4n3/3q4/2N2Q1P/PPP3P1/R3KR2 w Qk - 1 1";

#[test]
fn start_position() {
    let position = fen::parse(START).unwrap();
    assert_eq!(position.turn, Color::White);
    assert_eq!(position.board.pieces().count(), 32);
    let king = position.board.get(Square::parse("e1").unwrap()).unwrap();
    assert_eq!((king.color, king.role), (Color::White, Role::King));
    let queen = position.board.get(Square::parse("d8").unwrap()).unwrap();
    assert_eq!((queen.color, queen.role), (Color::Black, Role::Queen));
    assert!(position.board.get(Square::parse("e4").unwrap()).is_none());
}

#[test]
fn fixture_position() {
    let position = fen::parse(FIXTURE).unwrap();
    assert_eq!(position.turn, Color::White);
    let bishop = position.board.get(Square::parse("b7").unwrap()).unwrap();
    assert_eq!((bishop.color, bishop.role), (Color::White, Role::Bishop));
}

#[test]
fn black_to_move() {
    let position =
        fen::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b").unwrap();
    assert_eq!(position.turn, Color::Black);
    assert_eq!(position.turn.other(), Color::White);
    assert_eq!(position.turn.name(), "Black");
}

#[test]
fn rejects_malformed_fens() {
    assert_eq!(fen::parse("8/8/8/8/8/8/8 w"), Err(FenError::Ranks));
    assert_eq!(fen::parse(""), Err(FenError::Ranks));
    assert_eq!(
        fen::parse("rnbqkbnrp/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w"),
        Err(FenError::RankWidth(8))
    );
    assert_eq!(
        fen::parse("xnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w"),
        Err(FenError::Piece(8))
    );
    assert_eq!(
        fen::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR"),
        Err(FenError::Turn)
    );
    assert_eq!(
        fen::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR z"),
        Err(FenError::Turn)
    );
    assert_eq!(fen::parse("8/8/8/8/8/8/8/4K3 w"), Err(FenError::Kings));
    assert_eq!(fen::parse("4k3/8/8/8/8/8/8/K3K3 w"), Err(FenError::Kings));
    assert_eq!(fen::parse(&"a".repeat(101)), Err(FenError::TooLong));
}

#[test]
fn square_round_trip() {
    for name in ["a1", "h8", "e4"] {
        assert_eq!(Square::parse(name).unwrap().to_string(), name);
    }
    let a1 = Square::parse("a1").unwrap();
    let h8 = Square::parse("h8").unwrap();
    assert_eq!((a1.file(), a1.rank()), (0, 0));
    assert_eq!((h8.file(), h8.rank()), (7, 7));
    for bad in ["i1", "a9", "a", "A1", "a10"] {
        assert!(Square::parse(bad).is_none(), "{bad}");
    }
}

#[test]
fn uci_moves() {
    let mv = UciMove::parse("e2e4").unwrap();
    assert_eq!(mv.from, Square::parse("e2").unwrap());
    assert_eq!(mv.to, Square::parse("e4").unwrap());
    assert_eq!(mv.promotion, None);
    assert_eq!(mv.to_string(), "e2e4");

    let promo = UciMove::parse("e7e8q").unwrap();
    assert_eq!(promo.promotion, Some(Role::Queen));
    assert_eq!(promo.to_string(), "e7e8q");

    for bad in ["e2e4k", "e2e2", "e2", "E2E4", ""] {
        assert!(UciMove::parse(bad).is_none(), "{bad}");
    }
}
