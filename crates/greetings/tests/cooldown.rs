//! The `/good` rate limiters and the tier floors that bound them.
//!
//! The floors are the paid boundary: getting one wrong either hands a free
//! server the load profile a Pro server pays for, or refuses a paying one the
//! setting it bought.

use std::time::Duration;

use greetings::cooldown::{CooldownState, Verdict};
use greetings::{Cooldowns, GreetingsSettingsRow, GuildId, parse_cooldown};
use serenity::all::UserId;
use zayden_app::entitlement::Tier;
use zayden_core::cooldown::whole_secs;

const OFF: Cooldowns = Cooldowns { user_secs: 0, guild_secs: 0 };
const TEN_AND_FIVE: Cooldowns = Cooldowns { user_secs: 10, guild_secs: 5 };
const GUILD: GuildId = GuildId::new(1);
const ALICE: UserId = UserId::new(1);
const BOB: UserId = UserId::new(2);

// region: limiter

#[test]
fn a_zero_cooldown_never_blocks() {
    let state = CooldownState::new();

    assert_eq!(state.check_and_record(GUILD, ALICE, OFF), Verdict::Allowed);
    assert_eq!(
        state.check_and_record(GUILD, ALICE, OFF),
        Verdict::Allowed,
        "zero means the limiter is off, even against a use in the same instant"
    );
}

#[test]
fn a_first_use_is_always_allowed() {
    let state = CooldownState::new();

    assert_eq!(state.check_and_record(GUILD, ALICE, TEN_AND_FIVE), Verdict::Allowed);
}

#[test]
fn a_repeat_inside_the_window_reports_the_remaining_seconds() {
    let state = CooldownState::new();

    assert_eq!(state.check_and_record(GUILD, ALICE, TEN_AND_FIVE), Verdict::Allowed);
    let Verdict::UserWait(secs) = state.check_and_record(GUILD, ALICE, TEN_AND_FIVE)
    else {
        panic!("a repeat inside the window should be refused");
    };
    assert!((1..=10).contains(&secs), "{secs}");
}

#[test]
fn a_partial_second_rounds_up() {
    // Reporting 1 for 1.5s sends the user back a beat too early, which reads
    // as the bot lying about its own limit.
    assert_eq!(whole_secs(Duration::from_millis(1500)), 2);
    assert_eq!(whole_secs(Duration::from_millis(1)), 1);
    assert_eq!(whole_secs(Duration::ZERO), 1);
    assert_eq!(whole_secs(Duration::from_secs(3)), 3);
}

#[test]
fn the_guild_limiter_catches_a_member_who_has_not_used_it_themselves() {
    let state = CooldownState::new();

    assert_eq!(state.check_and_record(GUILD, ALICE, TEN_AND_FIVE), Verdict::Allowed);
    assert!(
        matches!(
            state.check_and_record(GUILD, BOB, TEN_AND_FIVE),
            Verdict::GuildWait(_)
        ),
        "the server-wide limiter exists precisely for the second person"
    );
}

#[test]
fn the_member_limit_is_reported_ahead_of_the_server_one() {
    // Both are breached. The member limit is the one they can wait out by
    // themselves, so naming the server-wide one would be unactionable advice.
    let state = CooldownState::new();

    assert_eq!(state.check_and_record(GUILD, ALICE, TEN_AND_FIVE), Verdict::Allowed);
    assert!(matches!(
        state.check_and_record(GUILD, ALICE, TEN_AND_FIVE),
        Verdict::UserWait(_)
    ));
}

#[test]
fn a_guild_refusal_does_not_consume_the_member_window() {
    let state = CooldownState::new();
    let limits = Cooldowns { user_secs: 5, guild_secs: 60 };

    assert_eq!(state.check_and_record(GUILD, ALICE, limits), Verdict::Allowed);
    assert!(matches!(
        state.check_and_record(GUILD, BOB, limits),
        Verdict::GuildWait(_)
    ));
    assert!(
        matches!(state.check_and_record(GUILD, BOB, limits), Verdict::GuildWait(_)),
        "the refused member must still be waiting on the guild, not on themselves"
    );
}

#[test]
fn a_shortened_cooldown_applies_immediately() {
    let state = CooldownState::new();

    assert_eq!(
        state.check_and_record(GUILD, ALICE, Cooldowns {
            user_secs: 60,
            guild_secs: 0
        }),
        Verdict::Allowed
    );
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(
        state.check_and_record(GUILD, ALICE, Cooldowns {
            user_secs: 1,
            guild_secs: 0
        }),
        Verdict::Allowed
    );
}

// endregion

// region: tier floors

#[test]
fn each_tier_floor_is_at_or_below_the_one_beneath_it() {
    let free = GreetingsSettingsRow::floors_for(Tier::Free);
    let pro = GreetingsSettingsRow::floors_for(Tier::Pro);
    let ultra = GreetingsSettingsRow::floors_for(Tier::Ultra);

    assert!(pro.user_secs < free.user_secs, "Pro must buy something");
    assert!(pro.guild_secs < free.guild_secs, "Pro must buy something");
    assert!(ultra.user_secs <= pro.user_secs);
    assert!(ultra.guild_secs <= pro.guild_secs);
}

#[test]
fn only_the_top_tier_can_switch_the_limiters_off() {
    assert!(
        GreetingsSettingsRow::floors_for(Tier::Free).guild_secs > 0,
        "a free server must not be able to reach an unmetered /good"
    );
    assert!(GreetingsSettingsRow::floors_for(Tier::Pro).guild_secs > 0);
    assert_eq!(GreetingsSettingsRow::floors_for(Tier::Ultra), OFF);
}

#[test]
fn clamping_raises_below_floor_values_and_leaves_the_rest_alone() {
    let floor = GreetingsSettingsRow::floors_for(Tier::Free);

    assert_eq!(
        Cooldowns { user_secs: 0, guild_secs: 0 }.clamp_to(floor),
        floor,
        "a lapsed subscription has to take the sub-floor setting with it"
    );
    assert_eq!(
        Cooldowns { user_secs: 60, guild_secs: 30 }.clamp_to(floor),
        Cooldowns { user_secs: 60, guild_secs: 30 },
        "a server is always free to be stricter than its floor"
    );
}

#[test]
fn clamping_caps_at_the_column_constraint() {
    let max = GreetingsSettingsRow::MAX_COOLDOWN_SECS;
    let clamped = Cooldowns { user_secs: max + 1, guild_secs: max + 1 }
        .clamp_to(GreetingsSettingsRow::floors_for(Tier::Free));

    assert_eq!(
        clamped,
        Cooldowns { user_secs: max, guild_secs: max },
        "anything above the CHECK constraint would fail the insert instead"
    );
}

// endregion

// region: drift guards

/// `empty()` supplies the row for a guild Postgres has never seen, and the
/// column defaults supply it for one it has. A mismatch means a guild's
/// cooldown silently changes the first time any greetings setting is saved.
#[test]
fn the_column_defaults_match_the_free_floor() {
    let migration = schema::MIGRATOR
        .iter()
        .find(|m| m.version == 26 && m.migration_type.is_up_migration())
        .expect("migration 0026 is embedded")
        .sql
        .as_str();
    let free = GreetingsSettingsRow::FREE_FLOORS;

    assert!(
        migration.contains(&format!(
            "user_cooldown_secs integer NOT NULL DEFAULT {}",
            free.user_secs
        )),
        "0026 must default user_cooldown_secs to the free floor",
    );
    assert!(
        migration.contains(&format!(
            "guild_cooldown_secs integer NOT NULL DEFAULT {}",
            free.guild_secs
        )),
        "0026 must default guild_cooldown_secs to the free floor"
    );
}

// endregion

// region: parsing

#[test]
fn a_blank_box_falls_back_to_the_floor_not_to_zero() {
    // Zero is the paid setting. An empty field must not be a back door to it.
    assert_eq!(parse_cooldown("", 15).unwrap(), 15);
    assert_eq!(parse_cooldown("   ", 15).unwrap(), 15);
}

#[test]
fn a_number_is_taken_as_written() {
    assert_eq!(parse_cooldown(" 42 ", 15).unwrap(), 42);
    assert_eq!(
        parse_cooldown("0", 15).unwrap(),
        0,
        "parsing accepts zero; the floor check is what refuses it"
    );
}

#[test]
fn nonsense_and_out_of_range_values_are_refused() {
    assert!(parse_cooldown("soon", 15).is_err());
    assert!(parse_cooldown("-1", 15).is_err());
    assert!(
        parse_cooldown(
            &(GreetingsSettingsRow::MAX_COOLDOWN_SECS + 1).to_string(),
            15
        )
        .is_err(),
        "the CHECK constraint would reject this at the database anyway"
    );
}

// endregion
