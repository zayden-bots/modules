use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use serenity::all::{
    Attachment,
    AttachmentId,
    ButtonStyle,
    CreateInteractionResponse,
    RoleId,
};
use zayden_app::drafts;
use zayden_core::mod_log::Entry;
use zayden_core::{
    Guard,
    HandlerError,
    IdMatch,
    ModalCtx,
    ModuleModal,
    as_i64,
    as_u64,
    button,
    parse_modal_components,
};

use crate::access::Caller;
use crate::components::own_post;
use crate::error::{Problem, Refusal};
use crate::fields::{Details, Kind, Terms, Upload, check_media};
use crate::log::{self, MarketEntry};
use crate::modals::{YES, input};
use crate::publish::{Extras, publish};
use crate::reply::{Reply, fix_button, media_button};
use crate::state::MarketState;
use crate::store::{self, Edited, Named, Status};
use crate::{ID, ids};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Details,
    Media,
    Edit,
    Sold,
    Report,
}

impl Form {
    pub(crate) const ALL: [Self; 5] =
        [Self::Details, Self::Media, Self::Edit, Self::Sold, Self::Report];

    const fn id(self) -> &'static str {
        match self {
            Self::Details => ids::DETAILS,
            Self::Media => ids::MEDIA,
            Self::Edit => ids::EDIT,
            Self::Sold => ids::SOLD,
            Self::Report => ids::REPORT,
        }
    }
}

pub(crate) struct MarketForm {
    pub(crate) form: Form,
    pub(crate) state: Arc<MarketState>,
}

#[async_trait]
impl ModuleModal for MarketForm {
    fn module(&self) -> Option<&'static str> {
        Some(ID)
    }

    fn id_match(&self) -> IdMatch {
        let id = self.form.id();
        if id.ends_with(':') {
            IdMatch::Prefix(Cow::Borrowed(id))
        } else {
            IdMatch::Exact(Cow::Borrowed(id))
        }
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        match self.form {
            Form::Details | Form::Media | Form::Report => Guard::Anyone,
            Form::Edit | Form::Sold => Guard::InHandler,
        }
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        let inputs = Inputs::read(cx);
        match self.form {
            Form::Details => details(cx, &self.state, &inputs).await,
            Form::Media => media(cx, &self.state, &inputs).await,
            Form::Edit => edit(cx, &inputs).await,
            Form::Sold => sold(cx, &inputs).await,
            Form::Report => report(cx, &self.state, &inputs).await,
        }
    }
}

struct Inputs<'a>(HashMap<Cow<'a, str>, Vec<Cow<'a, str>>>);

impl<'a> Inputs<'a> {
    fn read(cx: &'a ModalCtx<'_>) -> Self {
        Self(parse_modal_components(&cx.interaction.data.components))
    }

    fn all(&self, id: &str) -> Vec<&str> {
        self.0
            .get(id)
            .map_or_default(|values| values.iter().map(AsRef::as_ref).collect())
    }

    fn one(&self, id: &str) -> Option<&str> {
        self.0.get(id)?.first().map(AsRef::as_ref)
    }

    fn details(&self, now: Details) -> Details {
        let text = |id, now: String| self.one(id).map_or(now, ToOwned::to_owned);
        Details {
            item: text(input::ITEM, now.item),
            condition: text(input::CONDITION, now.condition),
            price: text(input::PRICE, now.price),
            country: text(input::COUNTRY, now.country),
            ships_to: text(input::SHIPS_TO, now.ships_to),
        }
    }

    fn terms(&self) -> Result<Terms, Problem> {
        Terms::check(self.one(input::PAYER), &self.all(input::OPTIONS))
    }
}

fn caller<'a>(cx: &'a ModalCtx<'_>) -> Result<Caller<'a>, HandlerError> {
    Caller::new(cx.interaction.guild_id, cx.interaction.member(), cx.me)
}

async fn respond(
    cx: &ModalCtx<'_>,
    response: CreateInteractionResponse<'_>,
) -> Result<(), HandlerError> {
    cx.interaction.create_response(&cx.ctx.http, response).await?;
    Ok(())
}

fn kind(cx: &ModalCtx<'_>) -> Result<Kind, HandlerError> {
    let id = cx.interaction.data.custom_id.as_str();
    Kind::parse(ids::argument(id)).ok_or_else(|| Refusal::NoDraft.into())
}

async fn save(
    cx: &ModalCtx<'_>,
    of: drafts::DraftRef<'_>,
    details: &Details,
) -> Result<(), HandlerError> {
    let fields = serde_json::to_value(details).map_err(HandlerError::new)?;
    let mut conn = cx.app.db.acquire().await?;
    drafts::save(&mut conn, of, &fields).await?;
    Ok(())
}

async fn details(
    cx: &ModalCtx<'_>,
    state: &MarketState,
    inputs: &Inputs<'_>,
) -> Result<(), HandlerError> {
    let kind = kind(cx)?;
    let member = caller(cx)?.id();
    let details = inputs.details(Details::default());
    save(cx, store::draft(member, kind), &details).await?;

    if let Err(problem) = details.check(kind) {
        let reply = Reply::new(problem.to_string()).button(fix_button(kind, "Fix"));
        return respond(cx, reply.private()).await;
    }
    match kind {
        Kind::Buy => publish(cx, state, kind, Extras::default()).await,
        Kind::Sell | Kind::Trade => {
            let reply = Reply::new(
                "Now add the video. I keep this form for 24 hours, and the same button on the panel brings it back.",
            )
            .button(media_button(kind, "Add video"))
            .button(fix_button(kind, "Change the form"));
            respond(cx, reply.private()).await
        },
    }
}

async fn media(
    cx: &ModalCtx<'_>,
    state: &MarketState,
    inputs: &Inputs<'_>,
) -> Result<(), HandlerError> {
    let kind = kind(cx)?;
    let files: Vec<&Attachment> = inputs
        .all(input::FILES)
        .into_iter()
        .filter_map(|id| id.parse::<AttachmentId>().ok())
        .filter_map(|id| cx.interaction.data.resolved.attachments.get(&id))
        .collect();
    let link = inputs.one(input::LINK).unwrap_or_default();

    let extras = match check_step(inputs, &files, link) {
        Ok(extras) => extras,
        Err(problem) => {
            let reply = Reply::new(problem.to_string())
                .button(media_button(kind, "Try again"));
            return respond(cx, reply.private()).await;
        },
    };
    publish(cx, state, kind, extras).await
}

fn check_step<'a>(
    inputs: &Inputs<'_>,
    files: &[&'a Attachment],
    link: &str,
) -> Result<Extras<'a>, Problem> {
    let terms = inputs.terms()?;
    let uploads: Vec<_> = files
        .iter()
        .map(|file| Upload {
            name: &file.filename,
            content_type: file.content_type.as_deref(),
            size: u64::from(file.size),
        })
        .collect();
    let media = check_media(&uploads, link, terms.has_drives)?;
    let file = |index: usize| files.get(index).copied();
    Ok(Extras {
        terms: Some(terms),
        video: media.video.and_then(file),
        others: media.others.into_iter().filter_map(file).collect(),
        link: media.link,
    })
}

async fn edit(cx: &ModalCtx<'_>, inputs: &Inputs<'_>) -> Result<(), HandlerError> {
    let member = caller(cx)?.id();
    let id = ids::number(&cx.interaction.data.custom_id);
    let listing = own_post(&cx.app, member, id).await?;
    let details = inputs.details(listing.details());

    let checked = details.check(listing.kind).and_then(|checked| {
        let terms = match listing.kind {
            Kind::Sell | Kind::Trade => Some(inputs.terms()?),
            Kind::Buy => None,
        };
        Ok((checked, terms))
    });
    let problem = match checked {
        Ok((checked, terms)) => {
            let mut tx = cx.app.db.begin().await?;
            let edited = store::edit(&mut tx, listing.id, &checked, terms).await?;
            match edited {
                Edited::Done(_) => {
                    if let Some(entry) = log::edited(&edited) {
                        let key = format!("edited:{}", cx.interaction.id);
                        log::write(&mut tx, member.guild, member.slot, &key, &entry)
                            .await?;
                    }
                    tx.commit().await?;
                    let text = "Saved. The post changes in a few seconds.";
                    return respond(cx, Reply::new(text).private()).await;
                },
                Edited::NotOpen => return Err(Refusal::NotOpen.into()),
                Edited::DrivesAdded => Problem::DrivesAdded,
            }
        },
        Err(problem) => problem,
    };

    let form = store::edit_form(listing.id);
    save(cx, store::edit_draft(member, &form), &details).await?;
    let fix = format!("{}{}{}", ids::EDIT, listing.id, ids::FIX);
    let reply = Reply::new(problem.to_string()).button(button(
        fix,
        "Fix",
        ButtonStyle::Primary,
    ));
    respond(cx, reply.private()).await
}

async fn sold(cx: &ModalCtx<'_>, inputs: &Inputs<'_>) -> Result<(), HandlerError> {
    let member = caller(cx)?.id();
    let id = ids::number(&cx.interaction.data.custom_id);
    let listing = own_post(&cx.app, member, id).await?;
    let partner = inputs
        .one(input::PARTNER)
        .and_then(|id| id.parse::<u64>().ok())
        .map(as_i64)
        .ok_or(Refusal::NotInterested)?;
    let everything = inputs.one(input::EVERYTHING) == Some(YES);

    let mut tx = cx.app.db.begin().await?;
    let trade =
        match store::name_partner(&mut tx, listing.id, partner, everything).await? {
            Named::Asked(trade) => trade,
            Named::NotOpen => return Err(Refusal::NotOpen.into()),
            Named::NotInterested => return Err(Refusal::NotInterested.into()),
            Named::Already => return Err(Refusal::NamedAlready.into()),
            Named::Refused => return Err(Refusal::ClaimRefused.into()),
            Named::Restricted => return Err(Refusal::OneBlocked.into()),
        };
    let entry = Entry::new("Trade named")
        .trade(&trade)
        .listing(&listing)
        .line("Was that everything", if everything { "yes" } else { "no" });
    let key = format!("named:{}", trade.id);
    log::write(&mut tx, member.guild, member.slot, &key, &entry).await?;
    tx.commit().await?;

    let after = if everything {
        "Your post is pending until they answer."
    } else {
        "Your post stays open."
    };
    let text = format!(
        "I ask <@{}> to confirm. Without an answer in 30 days it doesn't count. {after}",
        trade.partner.cast_unsigned()
    );
    respond(cx, Reply::new(text).private()).await
}

async fn report(
    cx: &ModalCtx<'_>,
    state: &MarketState,
    inputs: &Inputs<'_>,
) -> Result<(), HandlerError> {
    let member = caller(cx)?.id();
    let thread = as_i64(cx.interaction.channel_id.get());
    let listing = store::by_thread(&cx.app.db, thread)
        .await?
        .filter(|listing| listing.slot == member.slot)
        .ok_or(Refusal::NoPost)?;

    let status = match listing.status {
        Status::Posting | Status::Open => "open",
        Status::Pending => "pending",
        Status::Closed => "closed",
    };
    let entry = Entry::new("Report")
        .member("From", member.user)
        .member("Owner", listing.owner)
        .listing(&listing)
        .line("Status", status)
        .quote(inputs.one(input::REASON).unwrap_or_default());
    let key = format!("report:{}", cx.interaction.id);
    let settings = cx.app.settings.market.get(member.guild).await?;
    let role = settings.report_role_id.map(|id| RoleId::new(as_u64(id)));
    let mut tx = cx.app.db.begin().await?;
    if !log::report(&mut tx, member.guild, member.slot, &key, &entry, role).await? {
        return Err(Refusal::NoLog.into());
    }
    // Last, so a report nobody gets doesn't count.
    if !state.may_report(member) {
        return Err(Refusal::ReportedJustNow.into());
    }
    tx.commit().await?;
    let text = "Thanks. The moderators see this, and nobody else.";
    respond(cx, Reply::new(text).private()).await
}
