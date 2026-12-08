use counting::sequence::{PRIME_INDEX_CAP, Sequence, is_prime};

const fn all() -> [Sequence; 5] {
    [
        Sequence::Step { start: 1, step: 1 },
        Sequence::Primes,
        Sequence::Squares,
        Sequence::Triangular,
        Sequence::Fibonacci,
    ]
}

fn terms(sequence: Sequence, count: i64) -> Vec<Option<i64>> {
    (1..=count).map(|n| sequence.nth(n)).collect()
}

fn some(values: &[i64]) -> Vec<Option<i64>> {
    values.iter().copied().map(Some).collect()
}

#[test]
fn first_terms() {
    assert_eq!(terms(Sequence::Step { start: 1, step: 1 }, 3), some(&[1, 2, 3]));
    assert_eq!(
        terms(Sequence::Step { start: 10, step: -3 }, 5),
        some(&[10, 7, 4, 1, -2])
    );
    assert_eq!(terms(Sequence::Primes, 6), some(&[2, 3, 5, 7, 11, 13]));
    assert_eq!(terms(Sequence::Squares, 3), some(&[1, 4, 9]));
    assert_eq!(terms(Sequence::Triangular, 4), some(&[1, 3, 6, 10]));
    assert_eq!(terms(Sequence::Fibonacci, 6), some(&[1, 2, 3, 5, 8, 13]));
}

#[test]
fn nth_zero_is_none() {
    for sequence in all() {
        assert_eq!(sequence.nth(0), None);
    }
}

#[test]
fn overflow_is_none() {
    assert_eq!(Sequence::Step { start: i64::MAX, step: 1 }.nth(2), None);
    assert_eq!(Sequence::Squares.nth(3_037_000_500), None);
    assert_eq!(Sequence::Triangular.nth(i64::MAX), None);
    assert!(Sequence::Fibonacci.nth(91).is_some());
    assert_eq!(Sequence::Fibonacci.nth(92), None);
    assert_eq!(Sequence::Primes.successor(5, i64::MAX - 1), None);
}

#[test]
fn successor_matches_nth() {
    for sequence in all() {
        for k in 1..=200 {
            let current = sequence.nth(k);
            assert_eq!(
                current.and_then(|c| sequence.successor(k, c)),
                sequence.nth(k + 1),
                "{sequence:?} {k}"
            );
        }
    }
}

#[test]
fn index_of_inverts_nth() {
    for sequence in all() {
        for k in 1..=200 {
            if let Some(value) = sequence.nth(k) {
                assert_eq!(sequence.index_of(value), Some(k), "{sequence:?} {k}");
            }
        }
    }
}

#[test]
fn index_of_rejects_non_members() {
    assert_eq!(Sequence::Squares.index_of(2), None);
    assert_eq!(Sequence::Primes.index_of(4), None);
    assert_eq!(Sequence::Step { start: 1, step: 2 }.index_of(4), None);
    assert_eq!(Sequence::Fibonacci.index_of(4), None);
    assert_eq!(Sequence::Primes.index_of(PRIME_INDEX_CAP + 1), None);
}

#[test]
fn primality() {
    assert!(!is_prime(1));
    assert!(is_prime(2));
    assert!(!is_prime(561));
    assert!(is_prime(7919));
    assert!(is_prime(1_000_000_007));
}

#[test]
fn db_columns_round_trip() {
    for sequence in all() {
        let (kind, start, step) = sequence.columns();
        assert_eq!(Sequence::from_db(kind, start, step), Some(sequence));
    }
    assert_eq!(Sequence::from_db("nope", 1, 1), None);
}

#[test]
fn descriptions() {
    assert_eq!(Sequence::default().describe(), "Counting up from 1");
    assert_eq!(
        Sequence::Step { start: 5, step: 2 }.describe(),
        "Counting by 2 from 5"
    );
    assert_eq!(
        Sequence::Step { start: 5, step: -2 }.describe(),
        "Counting down by 2 from 5"
    );
}
