use contracts::levels::{level_for_total, level_up_xp};

fn incremental(total: i64) -> (i32, i64) {
    let mut level = 0;
    let mut xp = 0;
    for _ in 0..total {
        xp += 1;
        if xp >= i64::from(level_up_xp(level)) {
            xp -= i64::from(level_up_xp(level));
            level += 1;
        }
    }
    (level, xp)
}

#[test]
fn level_for_total_matches_incremental_rule_at_every_boundary() {
    let mut threshold = 0_i64;
    for level in 0..120 {
        for total in [threshold - 1, threshold, threshold + 1] {
            if total >= 0 {
                assert_eq!(
                    level_for_total(total).0,
                    incremental_level(total),
                    "total {total}"
                );
            }
        }
        threshold += i64::from(level_up_xp(level));
    }
}

fn incremental_level(total: i64) -> i32 {
    let mut level = 0;
    let mut remaining = total;
    while remaining >= i64::from(level_up_xp(level)) {
        remaining -= i64::from(level_up_xp(level));
        level += 1;
    }
    level
}

#[test]
fn level_for_total_matches_one_xp_at_a_time_for_small_totals() {
    for total in 0..3_000 {
        assert_eq!(level_for_total(total), incremental(total), "total {total}");
    }
}

#[test]
fn negative_total_is_level_zero() {
    assert_eq!(level_for_total(-5), (0, 0));
}
