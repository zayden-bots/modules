use serenity::all::audit_log::{
    Action,
    AuditLogEntry,
    AutoModAction,
    Change as AuditChange,
    ChannelAction,
    ChannelOverwriteAction,
    CommandPermissionsAction,
    EmojiAction,
    IntegrationAction,
    InviteAction,
    MemberAction,
    MessageAction,
    OnboardingAction,
    OnboardingPromptAction,
    RoleAction,
    ServerGuideAction,
    SoundboardSoundAction,
    StickerAction,
    WebhookAction,
};
use serenity::all::{
    Colour,
    GenericChannelId,
    GenericId,
    GuildId,
    PermissionOverwriteType,
    Permissions,
    Timestamp,
    UserId,
};
use zayden_app::mod_log::Source;
use zayden_core::as_i64;
use zayden_core::mod_log::Entry;

use crate::change::{Change, Side, permission_line, time_between, typed};

#[must_use]
pub fn entry(guild: GuildId, audited: &AuditLogEntry) -> Option<(Source, Entry)> {
    let (source, entry) = if let Some(what) = server(audited.action) {
        (Source::Server, what.entry(guild, audited)?)
    } else if let Action::Member(action) = audited.action {
        member(action, audited)?
    } else if let Action::Message(action) = audited.action {
        (Source::Messages, message(guild, action, audited))
    } else {
        return None;
    };
    Some((source, entry.at(audited.id.created_at())))
}

fn signed(mut entry: Entry, audited: &AuditLogEntry) -> Entry {
    if let Some(by) = audited.user_id {
        entry = entry.member("By", as_i64(by.get()));
    }
    match &audited.reason {
        Some(reason) => entry.line("Reason", typed(reason)),
        None => entry,
    }
}

#[derive(Clone, Copy)]
enum Step {
    Made,
    Changed,
    Gone,
}

#[derive(Clone, Copy)]
struct Thing {
    label: Option<&'static str>,
    name_key: &'static str,
    mention_prefix: Option<&'static str>,
    facts: &'static [&'static str],
}

const fn named(label: &'static str) -> Thing {
    Thing { label: Some(label), name_key: "name", mention_prefix: None, facts: &[] }
}

const SERVER: Thing =
    Thing { label: None, name_key: "", mention_prefix: None, facts: &[] };
const CHANNEL: Thing = Thing {
    mention_prefix: Some("#"),
    facts: &["type", "parent_id"],
    ..named("Channel")
};
const ROLE: Thing =
    Thing { mention_prefix: Some("@&"), facts: &["permissions"], ..named("Role") };
const INVITE: Thing = Thing {
    name_key: "code",
    facts: &["channel_id", "role_ids", "max_age", "max_uses", "temporary"],
    ..named("Code")
};
const WEBHOOK: Thing = Thing { facts: &["channel_id"], ..named("Webhook") };
const APP: Thing = Thing { facts: &["type"], ..named("App") };
const BOT: Thing = Thing { mention_prefix: Some("@"), ..named("Bot") };
const QUESTION: Thing = Thing { name_key: "title", ..named("Question") };

#[derive(Clone, Copy)]
struct What {
    title: &'static str,
    step: Step,
    thing: Thing,
}

const fn server(action: Action) -> Option<What> {
    use Step::{Changed, Gone, Made};

    let (title, step, thing) = match action {
        Action::GuildUpdate => ("Server settings changed", Changed, SERVER),
        Action::Channel(action) => match action {
            ChannelAction::Create => ("Channel created", Made, CHANNEL),
            ChannelAction::Update => ("Channel changed", Changed, CHANNEL),
            ChannelAction::Delete => ("Channel deleted", Gone, CHANNEL),
            ChannelAction::PositionUpdate => ("Channels reordered", Changed, SERVER),
        },
        Action::ChannelOverwrite(action) => match action {
            ChannelOverwriteAction::Create => {
                ("Channel permissions added", Made, CHANNEL)
            },
            ChannelOverwriteAction::Update => {
                ("Channel permissions changed", Changed, CHANNEL)
            },
            ChannelOverwriteAction::Delete => {
                ("Channel permissions removed", Gone, CHANNEL)
            },
        },
        Action::Role(action) => match action {
            RoleAction::Create => ("Role created", Made, ROLE),
            RoleAction::Update => ("Role changed", Changed, ROLE),
            RoleAction::Delete => ("Role deleted", Gone, ROLE),
            RoleAction::PositionUpdate => ("Roles reordered", Changed, SERVER),
        },
        Action::Invite(action) => match action {
            InviteAction::Create => ("Invite created", Made, INVITE),
            InviteAction::Update => ("Invite changed", Changed, INVITE),
            InviteAction::Delete => ("Invite deleted", Gone, INVITE),
        },
        Action::Webhook(action) => match action {
            WebhookAction::Create => ("Webhook created", Made, WEBHOOK),
            WebhookAction::Update => ("Webhook changed", Changed, WEBHOOK),
            WebhookAction::Delete => ("Webhook deleted", Gone, WEBHOOK),
        },
        Action::Emoji(action) => {
            let emoji = named("Emoji");
            match action {
                EmojiAction::Create => ("Emoji added", Made, emoji),
                EmojiAction::Update => ("Emoji changed", Changed, emoji),
                EmojiAction::Delete => ("Emoji deleted", Gone, emoji),
            }
        },
        Action::Sticker(action) => {
            let sticker = named("Sticker");
            match action {
                StickerAction::Create => ("Sticker added", Made, sticker),
                StickerAction::Update => ("Sticker changed", Changed, sticker),
                StickerAction::Delete => ("Sticker deleted", Gone, sticker),
            }
        },
        Action::SoundboardSound(action) => {
            let sound = named("Sound");
            match action {
                SoundboardSoundAction::Create => ("Sound added", Made, sound),
                SoundboardSoundAction::Update => ("Sound changed", Changed, sound),
                SoundboardSoundAction::Delete => ("Sound deleted", Gone, sound),
            }
        },
        Action::Integration(action) => match action {
            IntegrationAction::Create => ("App added", Made, APP),
            IntegrationAction::Update => ("App changed", Changed, APP),
            IntegrationAction::Delete => ("App removed", Gone, APP),
        },
        Action::Member(MemberAction::BotAdd) => ("Bot added", Made, BOT),
        Action::CommandPermissions(CommandPermissionsAction::Update) => {
            ("Command permissions changed", Changed, SERVER)
        },
        Action::AutoMod(action) => {
            let rule = named("Rule");
            match action {
                AutoModAction::RuleCreate => ("AutoMod rule created", Made, rule),
                AutoModAction::RuleUpdate => ("AutoMod rule changed", Changed, rule),
                AutoModAction::RuleDelete => ("AutoMod rule deleted", Gone, rule),
                // What AutoMod does has an alert channel in Discord already.
                AutoModAction::BlockMessage
                | AutoModAction::FlagToChannel
                | AutoModAction::UserCommunicationDisabled
                | AutoModAction::QuarantineUser => return None,
            }
        },
        Action::OnboardingPrompt(action) => {
            let question = QUESTION;
            match action {
                OnboardingPromptAction::Create => {
                    ("Onboarding question added", Made, question)
                },
                OnboardingPromptAction::Update => {
                    ("Onboarding question changed", Changed, question)
                },
                OnboardingPromptAction::Delete => {
                    ("Onboarding question deleted", Gone, question)
                },
            }
        },
        Action::Onboarding(OnboardingAction::Create | OnboardingAction::Update) => {
            ("Onboarding changed", Changed, SERVER)
        },
        Action::ServerGuide(
            ServerGuideAction::Create | ServerGuideAction::Update,
        ) => ("Server guide changed", Changed, SERVER),
        Action::Member(_)
        | Action::Message(_)
        | Action::StageInstance(_)
        | Action::ScheduledEvent(_)
        | Action::Thread(_)
        | Action::CreatorMonetization(_)
        | Action::VoiceChannelStatus(_)
        | Action::Unknown(_) => return None,
    };
    Some(What { title, step, thing })
}

impl What {
    fn entry(self, guild: GuildId, audited: &AuditLogEntry) -> Option<Entry> {
        let changes = Change::all(&audited.changes);
        let mut entry = Entry::new(self.title);
        if matches!(self.step, Step::Gone) {
            entry = entry.colour(Colour::ORANGE);
        }
        if let Some(label) = self.thing.label
            && let Some(target) = self.target(audited, &changes)
        {
            entry = entry.line(label, target);
        }

        let lines = if matches!(audited.action, Action::ChannelOverwrite(_)) {
            if let Some(whose) = overwritten(guild, audited) {
                entry = entry.line("For", whose);
            }
            overwrite(&audited.changes)
        } else if matches!(audited.action, Action::CommandPermissions(_)) {
            let app = audited.options.as_ref().and_then(|o| o.application_id);
            if let Some(app) = app {
                entry = entry.line("App", format!("<@{app}> (`{app}`)"));
            }
            // Its own id stands for every command that has no permissions of its
            // own.
            if let Some(target) = audited.target_id {
                let all = app.is_some_and(|app| app.get() == target.get());
                let which = if all {
                    "all without their own permissions".to_owned()
                } else {
                    format!("`{target}`")
                };
                entry = entry.line("Command", which);
            }
            command(guild, &audited.changes)
        } else if matches!(audited.action, Action::Channel(ChannelAction::Create)) {
            let mut lines = self.facts(&changes, Side::New);
            lines.extend(first_overwrites(guild, &audited.changes));
            lines
        } else {
            match self.step {
                Step::Made => self.facts(&changes, Side::New),
                Step::Gone => self.facts(&changes, Side::Old),
                Step::Changed => {
                    let shown: Vec<_> = changes
                        .iter()
                        .filter(|change| !change.is_ignored())
                        .collect();
                    if shown.is_empty() && !changes.is_empty() {
                        return None;
                    }
                    shown.into_iter().flat_map(Change::lines).collect()
                },
            }
        };
        Some(signed(entry, audited).body(&lines.join("\n")))
    }

    fn target(self, audited: &AuditLogEntry, changes: &[Change]) -> Option<String> {
        let side = match self.step {
            Step::Made => Some(Side::New),
            Step::Gone => Some(Side::Old),
            // Discord only names it when the name changed, and that has a line.
            Step::Changed => None,
        };
        let name = side.and_then(|side| {
            let key = self.thing.name_key;
            changes.iter().find(|change| change.is(key))?.value(side)?.as_str()
        });
        let id = audited.target_id;
        let exists = !matches!(self.step, Step::Gone)
            || matches!(audited.action, Action::ChannelOverwrite(_));
        let mention = self.thing.mention_prefix.zip(id).filter(|_| exists);

        let called: Vec<_> =
            [mention.map(|(prefix, id)| format!("<{prefix}{id}>")), name.map(typed)]
                .into_iter()
                .flatten()
                .collect();
        match id {
            Some(id) if called.is_empty() => Some(format!("`{id}`")),
            Some(id) => Some(format!("{} (`{id}`)", called.join(" "))),
            None => called.into_iter().next(),
        }
    }

    fn facts(self, changes: &[Change], side: Side) -> Vec<String> {
        self.thing
            .facts
            .iter()
            .filter_map(|key| changes.iter().find(|change| change.is(key)))
            .filter_map(|change| change.fact(side))
            .collect()
    }
}

fn role_or_everyone(guild: GuildId, role: &str) -> String {
    if role == guild.to_string() {
        "@everyone".to_owned()
    } else {
        format!("<@&{role}> (`{role}`)")
    }
}

fn overwritten(guild: GuildId, audited: &AuditLogEntry) -> Option<String> {
    let options = audited.options.as_ref()?;
    let id = options.id?.to_string();
    Some(match options.kind.as_deref() {
        Some("1" | "member") => format!("<@{id}> (`{id}`)"),
        _ => role_or_everyone(guild, &id),
    })
}

fn first_overwrites(guild: GuildId, changes: &[AuditChange]) -> Vec<String> {
    let overwrites = changes.iter().find_map(|change| {
        if let AuditChange::PermissionOverwrites { new, .. } = change {
            new.as_ref()
        } else {
            None
        }
    });
    let part = |word: &str, set: Permissions| {
        let names = set.get_permission_names();
        (!names.is_empty()).then(|| format!("{word} {}", names.join(", ")))
    };
    overwrites
        .into_iter()
        .flatten()
        .filter_map(|overwrite| {
            let whose = match overwrite.kind {
                PermissionOverwriteType::Member(id) => format!("<@{id}> (`{id}`)"),
                PermissionOverwriteType::Role(id) => {
                    role_or_everyone(guild, &id.to_string())
                },
            };
            let parts: Vec<_> =
                [part("allowed", overwrite.allow), part("denied", overwrite.deny)]
                    .into_iter()
                    .flatten()
                    .collect();
            (!parts.is_empty()).then(|| format!("{whose}: {}", parts.join("; ")))
        })
        .collect()
}

fn overwrite(changes: &[AuditChange]) -> Vec<String> {
    let mut old = (Permissions::empty(), Permissions::empty());
    let mut new = old;
    for change in changes {
        if let AuditChange::Allow { old: was, new: is } = change {
            (old.0, new.0) = (was.unwrap_or_default(), is.unwrap_or_default());
        }
        if let AuditChange::Deny { old: was, new: is } = change {
            (old.1, new.1) = (was.unwrap_or_default(), is.unwrap_or_default());
        }
    }
    [
        permission_line("Allowed", new.0 - old.0),
        permission_line("Denied", new.1 - old.1),
        permission_line("Back to default", (old.0 | old.1) - (new.0 | new.1)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn command(guild: GuildId, changes: &[AuditChange]) -> Vec<String> {
    let word = |allowed: Option<bool>| match allowed {
        Some(true) => "allowed",
        Some(false) => "denied",
        None => "not set",
    };
    changes
        .iter()
        .filter_map(|change| {
            let AuditChange::CommandPermissions { old_value, new_value } = change
            else {
                return None;
            };
            let whose = new_value.as_ref().or(old_value.as_ref())?;
            let whose = command_target(guild, &serde_json::to_value(whose).ok()?)?;
            let old = word(old_value.as_ref().map(|old| old.permission));
            let new = word(new_value.as_ref().map(|new| new.permission));
            Some(format!("{whose}: {old} → {new}"))
        })
        .collect()
}

fn command_target(guild: GuildId, whose: &serde_json::Value) -> Option<String> {
    const ROLE: u64 = 1;
    const USER: u64 = 2;

    let id = whose.get("id")?.as_str()?;
    Some(match whose.get("type")?.as_u64()? {
        ROLE => role_or_everyone(guild, id),
        USER => format!("<@{id}> (`{id}`)"),
        // Discord's id for every channel.
        _ if id == (guild.get() - 1).to_string() => "All channels".to_owned(),
        _ => format!("<#{id}> (`{id}`)"),
    })
}

fn member(action: MemberAction, audited: &AuditLogEntry) -> Option<(Source, Entry)> {
    let (title, colour) = match action {
        MemberAction::Kick => ("Member kicked", Colour::ORANGE),
        MemberAction::BanAdd => ("Member banned", Colour::DARK_RED),
        MemberAction::BanRemove => ("Ban lifted", Colour::BLURPLE),
        MemberAction::Prune => return Some((Source::Members, prune(audited))),
        MemberAction::Update => return Some((Source::Members, updated(audited)?)),
        MemberAction::RoleUpdate => return Some((Source::Members, roles(audited)?)),
        MemberAction::MemberMove => {
            return Some((Source::Voice, seated("Member moved by staff", audited)));
        },
        MemberAction::MemberDisconnect => {
            let title = "Member disconnected by staff";
            return Some((Source::Voice, seated(title, audited)));
        },
        MemberAction::BotAdd => return None,
    };
    let entry = targeted(Entry::new(title).colour(colour), audited);
    Some((Source::Members, signed(entry, audited)))
}

fn seated(title: &'static str, audited: &AuditLogEntry) -> Entry {
    let to = audited.options.as_ref().and_then(|options| options.channel_id);
    let entry = signed(Entry::new(title).colour(Colour::ORANGE), audited);
    let entry = match to {
        Some(to) => entry.line("To", format!("<#{to}> (`{to}`)")),
        None => entry,
    };
    // Discord adds repeats to the entry it already sent, without telling.
    entry.body(
        "-# Discord doesn't say which member, or when the same person does it again \
         right after.",
    )
}

fn message(guild: GuildId, action: MessageAction, audited: &AuditLogEntry) -> Entry {
    let (title, colour) = match action {
        MessageAction::Delete => ("Message deleted by staff", Colour::ORANGE),
        MessageAction::BulkDelete => ("Messages deleted by staff", Colour::ORANGE),
        MessageAction::Pin => ("Message pinned", Colour::BLURPLE),
        MessageAction::Unpin => ("Message unpinned", Colour::BLURPLE),
    };
    let mut entry = Entry::new(title).colour(colour);
    let options = audited.options.as_ref();
    let is_bulk = matches!(action, MessageAction::BulkDelete);
    let target = audited.target_id.map(GenericId::get);
    if let Some(author) = target.filter(|_| !is_bulk) {
        entry = entry.member("Author", as_i64(author));
    }
    let channel = if is_bulk {
        target
    } else {
        options.and_then(|options| options.channel_id).map(GenericChannelId::get)
    };
    if let Some(channel) = channel {
        entry = entry.line("Channel", format!("<#{channel}> (`{channel}`)"));
        if let Some(id) = options.and_then(|options| options.message_id) {
            let link =
                format!("https://discord.com/channels/{guild}/{channel}/{id}");
            entry = entry.line("Message", link);
        }
    }
    if is_bulk && let Some(count) = options.and_then(|options| options.count) {
        entry = entry.line("Messages", count.to_string());
    }
    let entry = signed(entry, audited);
    if !matches!(action, MessageAction::Delete) {
        return entry;
    }
    entry.body(
        "-# Discord doesn't say when the same person deletes more messages of this \
         author right after.",
    )
}

fn targeted(entry: Entry, audited: &AuditLogEntry) -> Entry {
    match audited.target_id {
        Some(target) => entry.member("Member", as_i64(target.get())),
        None => entry,
    }
}

fn prune(audited: &AuditLogEntry) -> Entry {
    let mut entry = Entry::new("Inactive members kicked").colour(Colour::ORANGE);
    let options = audited.options.as_ref();
    if let Some(removed) = options.and_then(|options| options.members_removed) {
        entry = entry.line("Members", removed.to_string());
    }
    if let Some(days) = options.and_then(|options| options.delete_member_days) {
        entry = entry.line("Days without a visit", days.to_string());
    }
    signed(entry, audited)
}

fn roles(audited: &AuditLogEntry) -> Option<Entry> {
    let mut lines = Vec::new();
    for change in &audited.changes {
        let (label, roles) =
            if let AuditChange::RolesAdded { new: Some(roles), .. } = change {
                ("Added", roles)
            } else if let AuditChange::RolesRemoved { new: Some(roles), .. } = change
            {
                ("Removed", roles)
            } else {
                continue;
            };
        let roles: Vec<_> = roles
            .iter()
            .map(|role| format!("<@&{}> {}", role.id, typed(&role.name)))
            .collect();
        lines.push(format!("**{label}:** {}", roles.join(", ")));
    }
    if lines.is_empty() {
        return None;
    }
    let entry = targeted(Entry::new("Member's roles changed"), audited);
    Some(signed(entry, audited).body(&lines.join("\n")))
}

fn updated(audited: &AuditLogEntry) -> Option<Entry> {
    let by_themselves =
        audited.user_id.map(UserId::get) == audited.target_id.map(GenericId::get);
    let at = audited.id.created_at();
    let timeout = audited.changes.iter().find_map(|change| {
        if let AuditChange::CommunicationDisabledUntil { new, .. } = change {
            Some(*new)
        } else {
            None
        }
    });
    let changes = Change::all(&audited.changes);
    let lines: Vec<_> = changes
        .iter()
        .filter(|change| !change.is_ignored())
        .filter(|change| !change.is("communication_disabled_until"))
        // Members can rename themselves.
        .filter(|change| !(by_themselves && change.is("nick")))
        .flat_map(Change::lines)
        .collect();

    let entry = match timeout {
        Some(until) => timed_out(audited, at, until),
        None if lines.is_empty() => return None,
        None => targeted(Entry::new("Member changed"), audited),
    };
    Some(signed(entry, audited).body(&lines.join("\n")))
}

fn timed_out(
    audited: &AuditLogEntry,
    at: Timestamp,
    until: Option<Timestamp>,
) -> Entry {
    let until = until.and_then(|until| Some((until, time_between(at, until)?)));
    let Some((until, lasts)) = until else {
        return targeted(Entry::new("Timeout lifted"), audited);
    };
    targeted(Entry::new("Member timed out").colour(Colour::ORANGE), audited)
        .line("Lasts", lasts)
        .line("Until", format!("<t:{}:f>", until.unix_timestamp()))
}
