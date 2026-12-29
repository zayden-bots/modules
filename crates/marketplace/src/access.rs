use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use serenity::all::{GuildId, Http, Member, RoleId};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_app::config::MarketSettingsRow;
use zayden_app::reputation;
use zayden_app::restrictions::{self, Action};
use zayden_app::role_grants::{RuleRef, Source};
use zayden_app::state::AppState;
use zayden_core::{
    CoreError,
    Give,
    HandlerError,
    Identity,
    as_i64,
    as_u64,
    grant_now,
    serenity_to_jiff,
};

use crate::ID;
use crate::error::Refusal;

const ROLE_RULE: &str = "access";
pub(crate) const NOT_LET_IN: &str = "\nI couldn't give you the role that lets you write here. Please tell a moderator.";

#[derive(Clone, Copy)]
pub(crate) struct Caller<'a> {
    pub(crate) guild: GuildId,
    pub(crate) member: &'a Member,
    me: Identity,
}

impl<'a> Caller<'a> {
    pub(crate) fn new(
        guild: Option<GuildId>,
        member: Option<&'a Member>,
        me: Identity,
    ) -> Result<Self, HandlerError> {
        let (Some(guild), Some(member)) = (guild, member) else {
            return Err(CoreError::MissingGuildId.into());
        };
        Ok(Self { guild, member, me })
    }

    pub(crate) const fn id(&self) -> reputation::Member {
        reputation::Member {
            guild: as_i64(self.guild.get()),
            slot: self.me.slot,
            user: as_i64(self.member.user.id.get()),
        }
    }

    pub(crate) fn joined(&self) -> Option<Timestamp> {
        self.member.joined_at.and_then(|at| serenity_to_jiff(&at).ok())
    }
}

#[must_use]
pub fn wait_until(
    joined: Option<Timestamp>,
    min_days: i16,
    now: Timestamp,
) -> Option<Timestamp> {
    let wait = SignedDuration::from_hours(i64::from(min_days) * 24);
    let ready = joined.unwrap_or(now).checked_add(wait).unwrap_or(Timestamp::MAX);
    (ready > now).then_some(ready)
}

pub(crate) async fn is_on(app: &AppState, guild: i64, slot: Slot) -> bool {
    match app.modules.states(guild, slot).await {
        Ok(states) => states.get(ID) != Some(&false),
        Err(error) => {
            warn!(?error, guild, "module state not read, marketplace left alone");
            false
        },
    }
}

pub(crate) const fn role_rule(guild: i64, me: Identity) -> RuleRef<'static> {
    RuleRef { guild, slot: me.slot, source: Source::Market, rule: ROLE_RULE }
}

pub(crate) fn trader_role(settings: &MarketSettingsRow) -> Option<RoleId> {
    settings.trader_role_id.map(|id| RoleId::new(as_u64(id)))
}

pub(crate) async fn check(
    app: &AppState,
    caller: Caller<'_>,
) -> Result<Arc<MarketSettingsRow>, HandlerError> {
    let id = caller.id();
    let settings =
        app.settings.market.try_get(id.guild).await?.ok_or(Refusal::NotSetUp)?;
    if settings.forum_id.is_none() {
        return Err(Refusal::NotSetUp.into());
    }
    if restrictions::is_restricted(&app.db, id.guild, id.user, Action::Trade).await?
    {
        return Err(Refusal::Blocked.into());
    }
    let wait =
        wait_until(caller.joined(), settings.min_member_days, Timestamp::now());
    if let Some(ready) = wait {
        return Err(Refusal::TooNew(ready.as_second()).into());
    }
    Ok(settings)
}

pub(crate) async fn let_in(
    http: &Http,
    pool: &PgPool,
    caller: Caller<'_>,
    settings: &MarketSettingsRow,
) -> bool {
    let Some(role) = trader_role(settings) else {
        return true;
    };
    let held = &caller.member.roles;
    if held.contains(&role) {
        return true;
    }
    let guild = caller.id().guild;
    let give =
        Give { user: caller.member.user.id, role, held: Some(held), reason: None };
    let rule = role_rule(guild, caller.me);
    match grant_now(http, pool, caller.me, rule, give).await {
        Ok(_) => true,
        Err(error) => {
            warn!(?error, guild, "trader role not given");
            false
        },
    }
}
