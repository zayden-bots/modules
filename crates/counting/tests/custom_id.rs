use counting::CountingError;
use counting::custom_id::{CountingId, LbNav};
use counting::leaderboard::{Board, MAX_PAGE, Period};

fn parse(input: &str) -> Result<CountingId, CountingError> {
    input.parse()
}

#[test]
fn round_trips_every_combination() {
    for board in Board::ALL {
        for period in [Period::All, Period::Month] {
            for nav in [LbNav::Prev, LbNav::Next] {
                for channel_id in [0, 0x0123_4567_89ab_cdef] {
                    let id = CountingId::Leaderboard {
                        board,
                        period,
                        channel_id,
                        page: 7,
                        nav,
                    };
                    assert_eq!(parse(&id.to_string()).unwrap(), id);
                }
            }
        }
    }
}

#[test]
fn encodes_server_scope_as_zero() {
    let id = CountingId::Leaderboard {
        board: Board::Users,
        period: Period::All,
        channel_id: 0,
        page: 1,
        nav: LbNav::Next,
    };
    assert_eq!(id.to_string(), "counting:lb:u:a:0000000000000000:1:n");
}

#[test]
fn rejects_malformed_ids() {
    let max_page = MAX_PAGE + 1;
    let cases = [
        "arcade:lb:u:a:0000000000000000:1:n".to_owned(),
        "counting:lb:u:a:00000000000000AB:1:n".to_owned(),
        "counting:lb:u:a:abcd:1:n".to_owned(),
        "counting:lb:u:a:0000000000000000:0:n".to_owned(),
        "counting:lb:u:a:0000000000000000:01:n".to_owned(),
        format!("counting:lb:u:a:0000000000000000:{max_page}:n"),
        "counting:lb:u:a:0000000000000000:1:n:x".to_owned(),
        "counting:lb:x:a:0000000000000000:1:n".to_owned(),
        "counting:lb:u:a:0000000000000000:1:q".to_owned(),
    ];
    for case in cases {
        assert!(
            matches!(parse(&case), Err(CountingError::InvalidCustomId(_))),
            "{case}"
        );
    }
}

#[test]
fn global_ids_round_trip_and_encode() {
    for board in Board::ALL {
        for period in [Period::All, Period::Month] {
            for nav in [LbNav::Prev, LbNav::Next] {
                let id =
                    CountingId::GlobalLeaderboard { board, period, page: 7, nav };
                assert_eq!(parse(&id.to_string()).unwrap(), id);
            }
        }
    }
    let id = CountingId::GlobalLeaderboard {
        board: Board::High,
        period: Period::Month,
        page: 3,
        nav: LbNav::Prev,
    };
    assert_eq!(id.to_string(), "counting:glb:h:m:3:p");
}

#[test]
fn rejects_malformed_global_ids() {
    let max_page = MAX_PAGE + 1;
    let cases = [
        "counting:glb:u:a:0:n".to_owned(),
        "counting:glb:u:a:01:n".to_owned(),
        format!("counting:glb:u:a:{max_page}:n"),
        "counting:glb:u:a:1:q".to_owned(),
        "counting:glb:u:a:1:n:x".to_owned(),
        "counting:glb:x:a:1:n".to_owned(),
        "counting:glb:u:x:1:n".to_owned(),
        "counting:glb:u:a:n".to_owned(),
    ];
    for case in cases {
        assert!(
            matches!(parse(&case), Err(CountingError::InvalidCustomId(_))),
            "{case}"
        );
    }
}
