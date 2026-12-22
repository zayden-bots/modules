use contracts::{Place, Subject};
use leaderboard::names::{Label, NameKey};
use serenity::all::{GenericChannelId, GuildId, UserId};

const GUILD: GuildId = GuildId::new(1);
const CHANNEL: GenericChannelId = GenericChannelId::new(2);
const USER: UserId = UserId::new(3);
const LOCAL: [Place; 2] =
    [Place::Server(GUILD), Place::Channel { guild: GUILD, channel: CHANNEL }];

#[test]
fn members_are_mentioned_locally_and_named_globally() {
    for place in LOCAL {
        assert_eq!(
            Label::of(place, Subject::User(USER)),
            Label::Mention("<@3>".into())
        );
    }
    assert_eq!(
        Label::of(Place::Global, Subject::User(USER)),
        Label::Name(NameKey::User(USER))
    );
}

#[test]
fn channels_are_mentioned_and_servers_named_everywhere() {
    for place in [LOCAL[0], LOCAL[1], Place::Global] {
        assert_eq!(
            Label::of(place, Subject::Channel(CHANNEL)),
            Label::Mention("<#2>".into())
        );
        assert_eq!(
            Label::of(place, Subject::Guild(GUILD)),
            Label::Name(NameKey::Guild(GUILD))
        );
    }
}
