use contracts::{Activity, ActivityEvent};
use counting::activity::{CountMessage, counted};
use counting::engine::{FailReason, SaveSource};
use counting::store::Verdict;
use serenity::all::{GenericChannelId, GuildId, MessageId, UserId};
use zayden_app::applications::Slot;

const COUNTED: Verdict = Verdict::Counted {
    value: 5,
    idx: 5,
    next: 6,
    new_record: false,
    user_correct: 1,
};

const COMPLETED: Verdict = Verdict::Completed {
    value: 100,
    reached: 100,
    restart: 1,
    new_record: true,
    user_correct: 1,
};

const fn sent(bot: bool) -> CountMessage {
    CountMessage {
        guild: GuildId::new(1),
        channel: GenericChannelId::new(2),
        message: MessageId::new(812),
        author: UserId::new(10),
        bot,
    }
}

fn event(verdict: &Verdict) -> Option<ActivityEvent> {
    counted(sent(false), Slot::Maria, verdict)
}

#[test]
fn a_correct_count_goes_to_its_author() {
    for verdict in [COUNTED, COMPLETED] {
        let ev = event(&verdict).unwrap();

        assert_eq!(ev.guild, GuildId::new(1));
        assert_eq!(ev.slot, Slot::Maria);
        assert_eq!(ev.user, UserId::new(10));
        assert_eq!(ev.channel, Some(GenericChannelId::new(2)));
        assert_eq!(ev.key, "count:812");
        assert_eq!(ev.kind, Activity::Counted);
        assert!(!ev.announce);
    }
}

#[test]
fn anything_but_a_correct_count_earns_nothing() {
    let verdicts = [
        Verdict::Saved {
            source: SaveSource::Personal,
            reason: FailReason::DoubleCount,
            quarters_left: 0,
            next: 6,
        },
        Verdict::Failed {
            reason: FailReason::DoubleCount,
            reached: 5,
            last_value: 5,
            best: 5,
            restart: 1,
            checkpoint: false,
            fail_role: None,
            ruined_by_recent: 1,
            timeout: None,
        },
        Verdict::WrongStart { expected: 1 },
        Verdict::Cooldown { remaining_secs: 3 },
        Verdict::Ignored,
    ];

    for verdict in verdicts {
        assert_eq!(event(&verdict), None, "{verdict:?}");
    }
}

#[test]
fn a_bot_earns_nothing() {
    assert_eq!(counted(sent(true), Slot::Zayden, &COUNTED), None);
}
