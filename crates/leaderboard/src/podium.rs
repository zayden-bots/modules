use contracts::eligibility::RewardRules;
use contracts::privacy::off_boards;
use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    Entry,
    Place,
    ScopeKind,
    Subject,
};
use jiff::Timestamp;
use jiff::civil::Date;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::{Connection, PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::claim;
use zayden_app::config::{Area, Shown, added, removed};
use zayden_app::entitlement::Feature;
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;
use zayden_app::role_grants::{self, RuleRef, Source};
use zayden_core::{EmojiCache, as_i64, as_u64};

use crate::announce::{self, Announcement, Line, period_name};
use crate::error::Result;
use crate::options::{cadence, stored_cadence};
use crate::render::value_text;
use crate::results::{self, Contest};
use crate::tasks;

pub const MAX_RULES: i64 = 25;
pub const MAX_PLACES: i16 = 25;

/// Pages read to find enough members who can win.
const MAX_PAGES: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: i64,
    pub board: String,
    /// Set when the board is ranked inside one channel.
    pub channel_id: Option<i64>,
    pub period: BoardPeriod,
    pub places: i16,
    pub role_id: Option<i64>,
    pub announce_channel_id: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct NewRule {
    pub board: &'static BoardDef,
    pub channel_id: Option<i64>,
    pub period: BoardPeriod,
    pub places: i16,
    pub role_id: Option<i64>,
    pub announce_channel_id: Option<i64>,
}

impl NewRule {
    fn is_valid(&self) -> bool {
        let scope = if self.channel_id.is_some() {
            ScopeKind::Channel
        } else {
            ScopeKind::Server
        };
        // Nobody wins an all-time board, so there is nothing to announce.
        let rewards = if self.period == BoardPeriod::All {
            self.role_id.is_some() && self.announce_channel_id.is_none()
        } else {
            self.role_id.is_some() || self.announce_channel_id.is_some()
        };
        self.board.ranks_users
            && self.board.scopes.contains(&scope)
            && self.board.periods.contains(&self.period)
            && (1..=MAX_PLACES).contains(&self.places)
            && rewards
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Added {
    Saved(i64),
    Exists,
    Full,
    /// The board does not offer this.
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Winner {
    pub rule: i64,
    pub start: Date,
    pub place: i16,
    pub user_id: i64,
    pub value: i64,
}

/// What a server needs for rules on this board.
#[must_use]
pub fn paid_feature(board: &BoardDef) -> Option<Feature> {
    board.key.starts_with("counting.").then_some(Feature::Counting)
}

pub(crate) const fn area(slot: Slot) -> Area {
    Area::new("Leaderboards").slot(slot)
}

fn rule_text(
    board: &str,
    ranked_in: Option<i64>,
    period: &str,
    places: i16,
    role: Option<i64>,
    announced_in: Option<i64>,
) -> String {
    let ranked_in = ranked_in.map_or_else(String::new, |channel| {
        format!(" in {}", Shown::channel(Some(channel)))
    });
    let role = role.map_or_else(String::new, |role| {
        format!(" get {}", Shown::role(Some(role)))
    });
    let announced_in = announced_in.map_or_else(String::new, |channel| {
        format!(", announced in {}", Shown::channel(Some(channel)))
    });
    format!("top {places} of {board} ({period}){ranked_in}{role}{announced_in}")
}

pub async fn list(pool: &PgPool, guild: i64, slot: Slot) -> sqlx::Result<Vec<Rule>> {
    let rows = sqlx::query!(
        "SELECT id, board, channel_id, period, places, role_id, announce_channel_id
         FROM podium_rules
         WHERE guild_id = $1 AND slot = $2
         ORDER BY board, period, id",
        guild,
        slot.as_str()
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            Some(Rule {
                id: row.id,
                board: row.board,
                channel_id: row.channel_id,
                period: BoardPeriod::parse(&row.period)?,
                places: row.places,
                role_id: row.role_id,
                announce_channel_id: row.announce_channel_id,
            })
        })
        .collect())
}

pub async fn last_winners(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<Vec<Winner>> {
    let rows = sqlx::query!(
        r#"SELECT r.id AS "rule!", w.period_start AS "start!: jiff_sqlx::Date",
                  w.place AS "place!", w.user_id AS "user_id!", w.value AS "value!"
           FROM podium_rules r
           CROSS JOIN LATERAL (
               SELECT max(period_start) AS last FROM podium_results
               WHERE rule = 'podium:' || r.id) l
           JOIN podium_results w
               ON w.rule = 'podium:' || r.id AND w.period_start = l.last
           WHERE r.guild_id = $1 AND r.slot = $2
           ORDER BY r.id, w.place"#,
        guild,
        slot.as_str()
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Winner {
            rule: row.rule,
            start: row.start.to_jiff(),
            place: row.place,
            user_id: row.user_id,
            value: row.value,
        })
        .collect())
}

/// Saves a rule and queues its first run. The caller has checked the role, the
/// channels and `paid_feature`.
pub async fn add(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    rule: &NewRule,
    by: Editor,
) -> sqlx::Result<Added> {
    if !rule.is_valid() {
        return Ok(Added::Invalid);
    }
    let area = area(slot);
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    lock_guild(&mut tx, guild).await?;

    let saved = sqlx::query!(
        r#"SELECT count(*) AS "count!",
                  COALESCE(bool_or(board = $3 AND channel_id IS NOT DISTINCT FROM $4
                      AND period = $5 AND role_id IS NOT DISTINCT FROM $6), FALSE) AS "exists!"
           FROM podium_rules WHERE guild_id = $1 AND slot = $2"#,
        guild,
        slot.as_str(),
        rule.board.key,
        rule.channel_id,
        rule.period.as_str(),
        rule.role_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if saved.exists {
        return Ok(Added::Exists);
    }
    if saved.count >= MAX_RULES {
        return Ok(Added::Full);
    }

    let id = sqlx::query_scalar!(
        "INSERT INTO podium_rules
             (guild_id, slot, board, channel_id, period, places, role_id,
              announce_channel_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING id",
        guild,
        slot.as_str(),
        rule.board.key,
        rule.channel_id,
        rule.period.as_str(),
        rule.places,
        rule.role_id,
        rule.announce_channel_id,
        by.user
    )
    .fetch_one(&mut *tx)
    .await?;
    tasks::queue_guild(&mut tx, guild, slot).await?;
    let line = added(rule_text(
        rule.board.label,
        rule.channel_id,
        cadence(rule.period),
        rule.places,
        rule.role_id,
        rule.announce_channel_id,
    ));
    area.log(&mut tx, guild, by, &[line]).await?;
    tx.commit().await?;
    Ok(Added::Saved(id))
}

pub(crate) async fn lock_guild(
    conn: &mut PgConnection,
    guild: i64,
) -> sqlx::Result<()> {
    ensure_guild(&mut *conn, guild).await?;
    sqlx::query_scalar!(
        "SELECT id FROM guilds WHERE id = $1 FOR NO KEY UPDATE",
        guild
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

pub async fn remove(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    id: i64,
    boards: &[&'static BoardDef],
    by: Editor,
) -> sqlx::Result<bool> {
    let area = area(slot);
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    // The row goes first: a run under way holds it until its grants are visible.
    let gone = sqlx::query!(
        "DELETE FROM podium_rules WHERE id = $1 AND guild_id = $2 AND slot = $3
         RETURNING board, channel_id, period, places, role_id, announce_channel_id",
        id,
        guild,
        slot.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(gone) = gone else {
        return Ok(false);
    };

    let name = id.to_string();
    let rule = RuleRef { guild, slot, source: Source::Podium, rule: &name };
    role_grants::release(&mut tx, rule).await?;
    let key = claim_key(id);
    sqlx::query!("DELETE FROM period_claims WHERE rule = $1", key)
        .execute(&mut *tx)
        .await?;
    announce::withdraw(&mut tx, guild, &key).await?;
    let board = boards.iter().find(|board| board.key == gone.board).map_or_else(
        || Shown::code(&gone.board).to_string(),
        |board| board.label.to_owned(),
    );
    let line = removed(rule_text(
        &board,
        gone.channel_id,
        stored_cadence(&gone.period),
        gone.places,
        gone.role_id,
        gone.announce_channel_id,
    ));
    area.log(&mut tx, guild, by, &[line]).await?;
    tx.commit().await?;
    Ok(true)
}

fn claim_key(id: i64) -> String {
    format!("podium:{id}")
}

async fn lock(conn: &mut PgConnection, id: i64) -> sqlx::Result<bool> {
    let found = sqlx::query_scalar!(
        "SELECT id FROM podium_rules WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(found.is_some())
}

const fn member(entry: &Entry) -> Option<UserId> {
    match entry.subject {
        Subject::User(user) => Some(user),
        Subject::Channel(_) | Subject::Guild(_) => None,
    }
}

/// One guild's rules at one moment.
#[derive(Clone, Copy)]
pub struct Podium<'a> {
    pub pool: &'a PgPool,
    pub guild: GuildId,
    pub slot: Slot,
    pub emojis: &'a EmojiCache,
    /// The guild's own.
    pub rewards: RewardRules,
    pub now: Timestamp,
}

impl Podium<'_> {
    pub async fn apply(
        &self,
        rule: &Rule,
        provider: &dyn BoardProvider,
        board: &'static BoardDef,
    ) -> Result<()> {
        if rule.period == BoardPeriod::All {
            self.follow(rule, provider, board).await
        } else {
            self.crown(rule, provider, board).await
        }
    }

    /// Reads through the pool, so call it before opening a transaction: a run that
    /// waits for a second connection could wait for itself.
    async fn winners(
        &self,
        rule: &Rule,
        provider: &dyn BoardProvider,
        board: &'static BoardDef,
        start: Option<Date>,
    ) -> Result<Vec<(i64, Entry)>> {
        let guild = self.guild;
        let place = rule.channel_id.map_or(Place::Server(guild), |channel| {
            let channel = GenericChannelId::new(as_u64(channel));
            Place::Channel { guild, channel }
        });
        let places = usize::try_from(rule.places).unwrap_or(0);

        let mut winners = Vec::new();
        for page in 1..=MAX_PAGES {
            let query = BoardQuery {
                slot: self.slot,
                board,
                place,
                period: rule.period,
                start,
                page,
            };
            let page = provider.page(self.pool, &query).await?;
            let users: Vec<_> = page.entries.iter().filter_map(member).collect();
            let restricted = off_boards(self.pool, guild, &users).await?;
            winners.extend(page.entries.into_iter().filter_map(|entry| {
                let user = member(&entry)?;
                (entry.value > 0
                    && self.rewards.accepts_account(user, self.now)
                    && !restricted.contains(&user))
                .then(|| (as_i64(user.get()), entry))
            }));
            if winners.len() >= places || !page.has_next {
                break;
            }
        }
        winners.truncate(places);
        Ok(winners)
    }

    async fn give(
        &self,
        conn: &mut PgConnection,
        rule: &Rule,
        role: i64,
        winners: &[(i64, Entry)],
    ) -> sqlx::Result<()> {
        let name = rule.id.to_string();
        let rule = RuleRef {
            guild: as_i64(self.guild.get()),
            slot: self.slot,
            source: Source::Podium,
            rule: &name,
        };
        let users: Vec<_> = winners.iter().map(|(user, _)| *user).collect();
        role_grants::set_holders(conn, rule, role, &users).await?;
        Ok(())
    }

    /// An all-time rule: the role follows the board.
    async fn follow(
        &self,
        rule: &Rule,
        provider: &dyn BoardProvider,
        board: &'static BoardDef,
    ) -> Result<()> {
        let Some(role) = rule.role_id else {
            return Ok(());
        };
        let winners = self.winners(rule, provider, board, None).await?;

        let mut tx = self.pool.begin().await?;
        if lock(&mut tx, rule.id).await? {
            self.give(&mut tx, rule, role, &winners).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// Settles every closed period once. Only the last one gives the role and is
    /// announced.
    async fn crown(
        &self,
        rule: &Rule,
        provider: &dyn BoardProvider,
        board: &'static BoardDef,
    ) -> Result<()> {
        let key = claim_key(rule.id);
        let mut conn = self.pool.acquire().await?;
        let starts =
            claim::unclaimed(&mut conn, &key, rule.period, self.now).await?;
        drop(conn);

        let last = starts.last().copied();
        for start in starts {
            let winners = self.winners(rule, provider, board, Some(start)).await?;

            let mut tx = self.pool.begin().await?;
            if !lock(&mut tx, rule.id).await? {
                return Ok(());
            }
            if !claim::claim(&mut tx, &key, start).await? {
                continue;
            }
            let contest = Contest {
                rule: &key,
                start,
                guild: Some(as_i64(self.guild.get())),
                slot: self.slot,
                board: board.key,
                period: rule.period,
            };
            let values = winners.iter().map(|(user, entry)| (*user, entry.value));
            results::store(&mut tx, contest, values).await?;

            if last == Some(start) {
                if let Some(role) = rule.role_id {
                    self.give(&mut tx, rule, role, &winners).await?;
                }
                if let Some(channel) = rule.announce_channel_id
                    && !winners.is_empty()
                {
                    let post =
                        self.announcement(rule, board, channel, start, &winners);
                    let task = announce::key(post.guild, &key, start);
                    announce::queue(&mut tx, self.slot, task, &post, self.now)
                        .await?;
                }
            }
            tx.commit().await?;
        }
        Ok(())
    }

    fn announcement(
        &self,
        rule: &Rule,
        board: &'static BoardDef,
        channel: i64,
        start: Date,
        winners: &[(i64, Entry)],
    ) -> Announcement {
        let what = if rule.period == BoardPeriod::Month {
            "Last month's winners"
        } else {
            "Last week's winners"
        };
        Announcement {
            guild: as_i64(self.guild.get()),
            channel,
            title: format!("{} {} · {what}", board.emoji, board.label),
            above: rule.channel_id.map(|channel| format!("In <#{channel}>")),
            lines: winners
                .iter()
                .map(|(user, entry)| Line {
                    user: *user,
                    text: value_text(board, entry, self.emojis),
                })
                .collect(),
            below: None,
            role: rule.role_id,
            footer: period_name(rule.period, start),
            by_name: false,
            attempt: 0,
        }
    }
}
