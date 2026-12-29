use std::collections::BTreeMap;

use serenity::all::{
    GuildChannel,
    GuildId,
    PermissionOverwrite,
    PermissionOverwriteType,
    Permissions,
    RoleId,
};
use zayden_core::{RoleRefusal, as_i64};

use crate::countries::Region;

struct TagUse {
    key: &'static str,
    label: &'static str,
    names: &'static [&'static str],
}

const USES: [TagUse; 6] = [
    TagUse {
        key: "sell",
        label: "Selling",
        names: &["selling", "sell", "forsale", "fs", "wts"],
    },
    TagUse {
        key: "trade",
        label: "Trading",
        names: &["trading", "trade", "fortrade", "ft", "swap"],
    },
    TagUse {
        key: "buy",
        label: "Buying",
        names: &["buying", "buy", "wanttobuy", "wtb", "wanted", "lookingfor"],
    },
    TagUse { key: "available", label: "Available", names: &["available", "open"] },
    TagUse { key: "pending", label: "Pending", names: &["pending", "onhold"] },
    TagUse { key: "closed", label: "Closed", names: &["closed", "sold", "done"] },
];

pub fn tag_uses() -> impl Iterator<Item = (&'static str, &'static str)> {
    USES.iter()
        .map(|tag| (tag.key, tag.label))
        .chain(Region::ALL.into_iter().map(|it| (it.tag(), it.label())))
}

fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn available_tags(forum: &GuildChannel) -> Vec<(i64, String)> {
    forum
        .available_tags
        .iter()
        .map(|tag| (as_i64(tag.id.get()), tag.name.to_string()))
        .collect()
}

#[must_use]
pub fn match_tags(
    available: &[(i64, String)],
    chosen: &BTreeMap<String, i64>,
) -> BTreeMap<String, i64> {
    let named = |names: &[String]| {
        names.iter().find_map(|name| {
            available.iter().find(|(_, tag)| plain(tag) == *name).map(|(id, _)| *id)
        })
    };
    tag_uses()
        .filter_map(|(key, label)| {
            let kept = chosen
                .get(key)
                .copied()
                .filter(|id| available.iter().any(|(tag, _)| tag == id));
            let id = kept.or_else(|| {
                let names = USES.iter().find(|tag| tag.key == key).map_or_else(
                    || vec![plain(label)],
                    |tag| tag.names.iter().map(|name| (*name).to_owned()).collect(),
                );
                named(&names)
            })?;
            Some((key.to_owned(), id))
        })
        .collect()
}

#[must_use]
pub fn role_permissions(
    guild: GuildId,
    everyone: Permissions,
    role: Option<(RoleId, Permissions)>,
    overwrites: &[PermissionOverwrite],
) -> Permissions {
    let base = everyone | role.map_or(Permissions::empty(), |(_, held)| held);
    if base.contains(Permissions::ADMINISTRATOR) {
        return Permissions::all();
    }
    let apply = |held: Permissions, id: RoleId| {
        overwrites
            .iter()
            .find(|it| it.kind == PermissionOverwriteType::Role(id))
            .map_or(held, |it| (held - it.deny) | it.allow)
    };
    let held = apply(base, RoleId::new(guild.get()));
    role.map_or(held, |(id, _)| apply(held, id))
}

pub const NEEDED: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::SEND_MESSAGES_IN_THREADS)
    .union(Permissions::MANAGE_THREADS)
    .union(Permissions::MANAGE_MESSAGES)
    .union(Permissions::EMBED_LINKS)
    .union(Permissions::ATTACH_FILES);

pub const LOG_NEEDED: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::EMBED_LINKS);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ping {
    Works,
    NotAllowed,
    RoleDeleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub bot: Permissions,
    pub everyone: Permissions,
    pub trader: Option<Permissions>,
    /// Why I can't give the trader role.
    pub refusal: Option<RoleRefusal>,
    pub tag_required: bool,
    pub log: Option<Permissions>,
    pub reports: Option<Permissions>,
    pub ping: Option<Ping>,
}

#[must_use]
pub fn problems(found: &Found, tags: &BTreeMap<String, i64>) -> Vec<String> {
    let mut problems = Vec::new();

    let missing = NEEDED.difference(found.bot);
    if !missing.is_empty() {
        problems.push(format!("I still need these in the forum: {missing}."));
    }
    if !found.everyone.contains(Permissions::VIEW_CHANNEL) {
        problems.push(
            "@everyone can't see the forum. That is fine if your members see it through another role."
                .to_owned(),
        );
    }
    let role_deleted = found.refusal == Some(RoleRefusal::Unknown);
    if role_deleted {
        problems.push(
            "The trader role was deleted, so nobody can reply. Pick another one with `role`."
                .to_owned(),
        );
    } else if let Some(refusal) = found.refusal {
        problems.push(format!("I can't give the trader role. {refusal}"));
    }
    if found.everyone.contains(Permissions::SEND_MESSAGES) {
        problems.push(
            "Turn off **Create Posts** for @everyone, or members can post without the form."
                .to_owned(),
        );
    }
    let replies = Permissions::SEND_MESSAGES_IN_THREADS;
    match found.trader {
        Some(trader) => {
            if found.everyone.contains(replies) {
                problems.push(
                    "Turn off **Send Messages in Posts** for @everyone, or new accounts can reply."
                        .to_owned(),
                );
            }
            if trader.contains(Permissions::SEND_MESSAGES)
                && !found.everyone.contains(Permissions::SEND_MESSAGES)
            {
                problems.push(
                    "Turn off **Create Posts** for the trader role, or traders can post without the form."
                        .to_owned(),
                );
            }
            if !trader.contains(replies) {
                problems.push(
                    "Turn on **Send Messages in Posts** for the trader role, or nobody can reply."
                        .to_owned(),
                );
            }
        },
        None if role_deleted => {},
        None => {
            problems.push(
                "There is no trader role, so I can't keep new accounts from replying. Pick one with `role`."
                    .to_owned(),
            );
            if !found.everyone.contains(replies) {
                problems.push(
                    "Nobody can reply, because @everyone has no **Send Messages in Posts**."
                        .to_owned(),
                );
            }
        },
    }
    let untagged: Vec<_> = tag_uses()
        .filter(|(key, _)| !tags.contains_key(*key))
        .map(|(_, label)| label)
        .collect();
    if !untagged.is_empty() {
        problems.push(format!(
            "The forum has no tag for: {}. Add them and run this again.",
            untagged.join(", ")
        ));
    }
    if found.tag_required {
        problems.push(
            "Turn off **Require people to select tags when posting**, or I may not be able to post."
                .to_owned(),
        );
    }
    problems.extend(log_problems(found));
    problems
}

fn log_problems(found: &Found) -> Vec<String> {
    let mut problems = Vec::new();
    if found.log.is_none() {
        let unseen = if found.reports.is_some() {
            "flagged replies"
        } else {
            "reports and flagged replies"
        };
        problems.push(format!(
            "There is no log channel, so nobody sees {unseen}. Pick one on the dashboard."
        ));
    }
    for (name, held) in
        [("log channel", found.log), ("channel for reports", found.reports)]
    {
        let missing =
            held.map_or(Permissions::empty(), |held| LOG_NEEDED.difference(held));
        if !missing.is_empty() {
            problems.push(format!(
                "I can't write in the {name}, so what I send there gets lost. If it still exists, I need these there: {missing}."
            ));
        }
    }
    match found.ping {
        Some(Ping::NotAllowed) => problems.push(
            "I can't mention the role for reports. Allow anyone to mention it, or give me **Mention @everyone, @here and All Roles**."
                .to_owned(),
        ),
        Some(Ping::RoleDeleted) => problems.push(
            "The role for reports was deleted. Pick another one on the dashboard."
                .to_owned(),
        ),
        Some(Ping::Works) | None => {},
    }
    problems
}
