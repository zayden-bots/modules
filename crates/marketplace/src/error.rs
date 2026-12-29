use std::borrow::Cow;

use zayden_core::{HandlerError, Respond, escape_markdown};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("\"{0}\" is empty.")]
    Blank(&'static str),
    #[error(
        "\"{0}\" has an email address in it. Posts are public, so share it in DMs once you have a deal."
    )]
    Email(&'static str),
    #[error(
        "\"{0}\" has a phone number in it. Posts are public, so share it in DMs once you have a deal."
    )]
    Phone(&'static str),
    #[error("The price needs a number, such as 120 EUR.")]
    NoPrice,
    #[error(
        "I don't know the country \"{}\". Write only its English name or two-letter code, such as Germany or DE.",
        escape_markdown(.0)
    )]
    UnknownCountry(String),
    #[error("Choose who pays for shipping.")]
    NoPayer,
    #[error("Wipe the drives before you post them, then tick \"Drives are wiped\".")]
    NotWiped,
    #[error(
        "With drives, add a file besides the video, such as the SMART report or a photo of it."
    )]
    NoDriveFile,
    #[error(
        "This post was made without drives. Make a new one, so it has a file about them."
    )]
    DrivesAdded,
    #[error("Add a video of the item, as a file or as an `https://` link.")]
    NoVideo,
    #[error("The video link has to be a full address that starts with `https://`.")]
    BadLink,
    #[error(
        "Links to files on Discord stop working after a while. Attach the video itself instead."
    )]
    DiscordLink,
    #[error(
        "The video is larger than 20 MB. Put it on a video site and add the link instead."
    )]
    VideoTooLarge,
    #[error("The files besides the video are larger than 20 MB together.")]
    FilesTooLarge,
    #[error(
        "I can't post \"{}\". Files have to be videos, images, PDF or text.",
        escape_markdown(.0)
    )]
    FileType(String),
}

impl Respond for Problem {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Owned(self.to_string()))
    }
}

impl From<Problem> for HandlerError {
    fn from(problem: Problem) -> Self {
        Self::from_respond(problem)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error(
        "The marketplace isn't set up yet. An admin can do that with `/admin market`."
    )]
    NotSetUp,
    #[error("The marketplace is turned off in that server.")]
    Off,
    /// Holds the time from which it works, in seconds.
    #[error("You are new here. You can use the marketplace from <t:{0}:f>.")]
    TooNew(i64),
    #[error("A moderator blocked you from the marketplace.")]
    Blocked,
    #[error(
        "You can make {0} posts in 24 hours, and closed ones count. Try again later."
    )]
    DailyLimit(i64),
    #[error(
        "I don't have this form any more. It was posted already or is older than 24 hours. Start again from the marketplace panel."
    )]
    NoDraft,
    #[error(
        "I don't know this post. It may still be on its way, so try again in a moment."
    )]
    NoPost,
    #[error("Only the owner of this post can do that.")]
    NotOwner,
    #[error("This is your own post.")]
    OwnPost,
    #[error("This post is closed.")]
    Closed,
    #[error("This doesn't work once a post is pending or closed.")]
    NotOpen,
    #[error(
        "They haven't pressed **I'm interested** on this post. Ask them to do that first."
    )]
    NotInterested,
    #[error("Press **I'm interested** on this post first.")]
    NotInterestedYet,
    #[error(
        "There is a trade between you two on this post already. If it waits for you, you can answer it with **My posts** on the marketplace panel."
    )]
    NamedAlready,
    #[error(
        "You said this before, and it was turned down. The owner can still name you."
    )]
    ClaimRefused,
    #[error("A moderator blocked one of you from the marketplace.")]
    OneBlocked,
    #[error("This trade is settled already.")]
    Settled,
    #[error("Somebody else has to answer this.")]
    NotAsked,
    #[error(
        "Discord doesn't let me change this post right now. Try again in 10 minutes."
    )]
    Busy,
    #[error("You reported something a moment ago. Try again in a minute.")]
    ReportedJustNow,
    #[error(
        "This server has no log for reports, so nobody would see this. Please tell a moderator directly."
    )]
    NoLog,
}

impl Respond for Refusal {
    fn user_message(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Owned(self.to_string()))
    }
}

impl From<Refusal> for HandlerError {
    fn from(refusal: Refusal) -> Self {
        Self::from_respond(refusal)
    }
}
