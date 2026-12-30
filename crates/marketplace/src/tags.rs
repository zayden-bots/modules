use std::collections::BTreeMap;
use std::time::Duration;

use serenity::all::{
    ChannelId,
    CreateActionRow,
    CreateComponent,
    CreateSelectMenu,
    CreateSelectMenuKind,
    CreateSelectMenuOption,
    EditInteractionResponse,
    EditThread,
    ForumTagId,
    GuildId,
    GuildThread,
    Http,
};
use tokio::time::timeout;
use zayden_app::state::AppState;
use zayden_core::mod_log::Entry;
use zayden_core::{ComponentCtx, HandlerError, as_i64, as_u64, escape_markdown};

use crate::error::Refusal;
use crate::forum::{is_gone, thread_id};
use crate::log::{self, MarketEntry};
use crate::reply::settled_text;
use crate::setup::{available_tags, match_tags};
use crate::store::{self, Listing};
use crate::tasks::queue_sync;
use crate::{ids, render};

/// The most Discord allows on one post.
pub const PER_POST: usize = 5;
/// A refused rename may hold this up for ten minutes, and Serenity would wait.
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    pub staff_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostTags {
    ours: Vec<i64>,
    staff: Vec<i64>,
    free: Vec<(Tag, bool)>,
}

impl PostTags {
    #[must_use]
    pub fn new(
        listing: &Listing,
        available: Vec<Tag>,
        chosen: &BTreeMap<String, i64>,
        applied: &[i64],
    ) -> Self {
        let named: Vec<_> =
            available.iter().map(|tag| (tag.id, tag.name.clone())).collect();
        let known = match_tags(&named, chosen);
        let wanted = render::tags(listing, &known);
        let ours: Vec<_> = available
            .iter()
            .map(|tag| tag.id)
            .filter(|id| wanted.contains(id))
            .collect();

        let mut staff = Vec::new();
        let mut free = Vec::new();
        for tag in available {
            if known.values().any(|id| *id == tag.id) {
                continue;
            }
            let on = applied.contains(&tag.id);
            if !tag.staff_only {
                free.push((tag, on));
            } else if on {
                staff.push(tag.id);
            }
        }
        staff.truncate(PER_POST.saturating_sub(ours.len()));
        Self { ours, staff, free }
    }

    #[must_use]
    pub fn free(&self) -> &[(Tag, bool)] {
        &self.free
    }

    #[must_use]
    pub const fn room(&self) -> usize {
        PER_POST.saturating_sub(self.ours.len() + self.staff.len())
    }

    #[must_use]
    pub fn pick(&self, picked: &[i64]) -> Vec<&Tag> {
        self.free
            .iter()
            .map(|(tag, _)| tag)
            .filter(|tag| picked.contains(&tag.id))
            .take(self.room())
            .collect()
    }

    fn now(&self) -> Vec<i64> {
        self.free.iter().filter(|(_, on)| *on).map(|(tag, _)| tag.id).collect()
    }

    #[must_use]
    pub fn with(&self, picked: &[i64]) -> Vec<i64> {
        let free = self.pick(picked).into_iter().map(|tag| tag.id);
        self.ours.iter().chain(&self.staff).copied().chain(free).collect()
    }

    #[must_use]
    pub fn kept(&self) -> Vec<i64> {
        self.with(&self.now())
    }
}

pub(crate) fn ids_of(tags: &[i64]) -> Vec<ForumTagId> {
    tags.iter().map(|id| ForumTagId::new(as_u64(*id))).collect()
}

pub(crate) async fn read(
    http: &Http,
    forum: ChannelId,
    listing: &Listing,
    chosen: &BTreeMap<String, i64>,
    applied: &[ForumTagId],
) -> serenity::Result<PostTags> {
    let guild = GuildId::new(as_u64(listing.guild));
    let forum = forum.to_guild_channel(http, Some(guild)).await?;
    let available = available_tags(&forum)
        .into_iter()
        .zip(&forum.available_tags)
        .map(|((id, name), tag)| Tag { id, name, staff_only: tag.moderated })
        .collect();
    let applied: Vec<_> = applied.iter().map(|id| as_i64(id.get())).collect();
    Ok(PostTags::new(listing, available, chosen, &applied))
}

async fn load(
    http: &Http,
    app: &AppState,
    listing: &Listing,
) -> Result<(GuildThread, PostTags), HandlerError> {
    let id = listing.thread.map(thread_id).ok_or(Refusal::NoPost)?;
    let thread = match http.get_channel(id.widen()).await {
        Ok(channel) => channel.thread().ok_or(Refusal::NoPost)?,
        Err(error) if is_gone(&error) => return Err(Refusal::NoPost.into()),
        Err(error) => return Err(error.into()),
    };
    let settings = app.settings.market.get(listing.guild).await?;
    let forum = thread.parent_id;
    let tags =
        read(http, forum, listing, &settings.tags, &thread.applied_tags).await?;
    Ok((thread, tags))
}

#[must_use]
pub fn menu(listing: i64, tags: &PostTags) -> Option<CreateComponent<'static>> {
    let most = tags.room().min(tags.free.len());
    let most = u8::try_from(most).ok().filter(|most| *most > 0)?;
    let on = tags.now();
    let on: Vec<_> = tags.pick(&on).into_iter().map(|tag| tag.id).collect();
    let options: Vec<_> = tags
        .free
        .iter()
        .map(|(tag, _)| {
            CreateSelectMenuOption::new(tag.name.clone(), tag.id.to_string())
                .default_selection(on.contains(&tag.id))
        })
        .collect();
    let kind = CreateSelectMenuKind::String { options: options.into() };
    let menu = CreateSelectMenu::new(format!("{}{listing}", ids::TAG_PICK), kind)
        .placeholder("More tags")
        .min_values(0)
        .max_values(most);
    Some(CreateComponent::ActionRow(CreateActionRow::SelectMenu(menu)))
}

pub(crate) async fn offer(
    cx: &ComponentCtx<'_>,
    listing: &Listing,
) -> Result<(), HandlerError> {
    let http = &cx.ctx.http;
    cx.interaction.defer_ephemeral(http).await?;
    let (text, menu) = match load(http, &cx.app, listing).await {
        Ok((_, tags)) => {
            let menu = menu(listing.id, &tags);
            let text = if menu.is_some() {
                "Pick more tags for your post, or take some off. I set the type, the status and the region myself."
            } else if tags.free.is_empty() {
                "This forum has no tags besides those I set: the type, the status and the region."
            } else {
                "There is no room for another tag. Discord allows 5 on a post."
            };
            (Ok(text.to_owned()), menu)
        },
        Err(error) => (Err(error), None),
    };
    let response = EditInteractionResponse::new()
        .content(settled_text(text))
        .components(menu.into_iter().collect::<Vec<_>>());
    cx.interaction.edit_response(http, response).await?;
    Ok(())
}

pub async fn change(
    http: &Http,
    app: &AppState,
    listing: &Listing,
    picked: &[i64],
    key: &str,
) -> Result<Vec<String>, HandlerError> {
    let (thread, tags) = load(http, app, listing).await?;
    let names: Vec<_> = tags
        .pick(picked)
        .into_iter()
        .map(|tag| escape_markdown(&tag.name))
        .collect();
    let new = tags.with(picked);
    if new == tags.kept() {
        return Ok(names);
    }

    let mut edit = EditThread::new().applied_tags(ids_of(&new));
    if thread.thread_metadata.archived() {
        edit = edit.archived(false);
    }
    let Ok(edited) = timeout(TIMEOUT, thread.id.edit(http, edit)).await else {
        return Err(Refusal::Busy.into());
    };
    edited?;

    let list = if names.is_empty() { "none".to_owned() } else { names.join(", ") };
    let entry = Entry::new("Tags changed")
        .member("Owner", listing.owner)
        .listing(listing)
        .line("Tags by the owner", list);
    let mut tx = app.db.begin().await?;
    store::renew(&mut *tx, listing.id).await?;
    let key = format!("tags:{key}");
    log::write(&mut tx, listing.guild, listing.slot, &key, &entry).await?;
    // The edit went by the old status, and may have opened a closed thread.
    let now = store::get(&mut *tx, listing.id).await?;
    if let Some(now) = now.filter(|now| now.status != listing.status) {
        queue_sync(&mut tx, &now).await?;
    }
    tx.commit().await?;
    Ok(names)
}

pub(crate) async fn pick(
    cx: &ComponentCtx<'_>,
    listing: &Listing,
    picked: &[i64],
) -> Result<(), HandlerError> {
    let http = &cx.ctx.http;
    cx.interaction.defer(http).await?;
    let key = cx.interaction.id.to_string();
    let text = change(http, &cx.app, listing, picked, &key).await.map(|names| {
        if names.is_empty() {
            "Saved. Your post has only the tags I set.".to_owned()
        } else {
            format!("Saved. Your post also has: {}.", names.join(", "))
        }
    });
    let response = EditInteractionResponse::new()
        .content(settled_text(text))
        .components(vec![]);
    cx.interaction.edit_response(http, response).await?;
    Ok(())
}
