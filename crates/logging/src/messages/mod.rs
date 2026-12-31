mod buffer;
mod entries;
mod recorder;

pub use buffer::{Buffer, MOST_WAITING};
pub use recorder::Recorder;
use serenity::all::{
    Attachment,
    Event,
    GuildId,
    Message,
    MessageId,
    MessageType,
    StickerItem,
    UserId,
};
use serenity::model::Timestamp;
use zayden_app::categories::Categories;
use zayden_app::logged_messages::Said;
use zayden_core::as_i64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Happened {
    pub guild: GuildId,
    /// Where it was written, then the channel and the category that is in.
    pub places: Vec<i64>,
    pub at: Timestamp,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Sent(Written),
    Changed(Written),
    Deleted(i64),
    DeletedTogether(Vec<i64>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub id: i64,
    pub edited_at: Option<Timestamp>,
    pub roles: Vec<i64>,
    pub said: Option<Said>,
}

impl Happened {
    #[must_use]
    pub fn from_event(
        event: &Event,
        me: UserId,
        categories: &Categories,
    ) -> Option<Self> {
        let (guild, channel, what) = if let Event::MessageCreate(sent) = event {
            let message = &sent.message;
            let what = What::Sent(Written::from_message(message, me));
            (message.guild_id?, message.channel_id, what)
        } else if let Event::MessageUpdate(changed) = event {
            let message = &changed.message;
            let what = What::Changed(Written::from_message(message, me));
            (message.guild_id?, message.channel_id, what)
        } else if let Event::MessageDelete(deleted) = event {
            let what = What::Deleted(number(deleted.message_id));
            (deleted.guild_id?, deleted.channel_id, what)
        } else if let Event::MessageDeleteBulk(deleted) = event {
            let ids = deleted.ids.iter().copied().map(number).collect();
            (deleted.guild_id?, deleted.channel_id, What::DeletedTogether(ids))
        } else {
            return None;
        };
        Some(Self {
            guild,
            places: categories.around(as_i64(guild.get()), as_i64(channel.get())),
            at: Timestamp::now(),
            what,
        })
    }
}

impl Written {
    fn from_message(message: &Message, me: UserId) -> Self {
        let by_someone = message.author.id != me
            && matches!(
                message.kind,
                MessageType::Regular | MessageType::InlineReply
            );
        let roles = message.member.iter().flat_map(|member| &member.roles);
        Self {
            id: number(message.id),
            edited_at: message.edited_timestamp,
            roles: roles.map(|role| as_i64(role.get())).collect(),
            said: by_someone.then(|| said(message)),
        }
    }
}

fn said(message: &Message) -> Said {
    let mut text = vec![message.content.to_string()];
    let mut files = attached(&message.attachments, &message.sticker_items);
    for forwarded in &message.message_snapshots {
        text.push(format!("Forwarded: {}", forwarded.content));
        files.extend(attached(&forwarded.attachments, &forwarded.sticker_items));
    }
    let poll = message.poll.as_ref().and_then(|poll| poll.question.text.as_ref());
    text.extend(poll.map(|question| format!("Poll: {question}")));
    text.retain(|part| !part.is_empty());
    Said {
        author: as_i64(message.author.id.get()),
        name: message.author.name.to_string(),
        bot: message.author.bot() || message.webhook_id.is_some(),
        text: text.join("\n"),
        files,
    }
}

fn attached(files: &[Attachment], stickers: &[StickerItem]) -> Vec<String> {
    let files = files
        .iter()
        .map(|file| file.title.as_ref().unwrap_or(&file.filename).to_string());
    let stickers = stickers.iter().map(|it| format!("{} (sticker)", it.name));
    files.chain(stickers).collect()
}

const fn number(message: MessageId) -> i64 {
    as_i64(message.get())
}
