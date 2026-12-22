use async_trait::async_trait;
use contracts::board::MAX_PAGE;
use contracts::{
    BoardDef,
    BoardGroup,
    BoardPage,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    ScopeKind,
    Subject,
    Unit,
};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff_sqlx::ToSqlx;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::stats::StatDef;
use zayden_core::paginate::{PAGE_SIZE, Window};
use zayden_core::{as_i64, as_u64};

use crate::shop::{EGGPLANT, LOTTO_TICKET};

pub const HIGHERLOWER: StatDef = StatDef::max("gambling.higherlower");

static GROUP: BoardGroup = BoardGroup {
    name: "gambling",
    description: "Coins, items and game scores.",
    option: "board",
};

const COINS: BoardDef = BoardDef {
    key: "gambling.coins",
    choice: "coins",
    label: "Coins",
    emoji: "🪙",
    value_label: "Coins",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Global],
    periods: &[BoardPeriod::All],
    note: None,
    empty: "Nobody is on this board yet.",
    ranks_users: true,
};

static BOARDS: [BoardDef; 5] = [
    COINS,
    BoardDef {
        key: "gambling.gems",
        choice: "gems",
        label: "Gems",
        emoji: "💎",
        value_label: "Gems",
        unit: Unit::Emoji("💎"),
        ..COINS
    },
    BoardDef {
        key: "gambling.eggplants",
        choice: "eggplants",
        label: EGGPLANT.name,
        emoji: "🍆",
        value_label: "Eggplants",
        unit: Unit::Emoji("🍆"),
        ..COINS
    },
    BoardDef {
        key: "gambling.lottotickets",
        choice: "lottotickets",
        label: LOTTO_TICKET.name,
        emoji: "🎟️",
        value_label: "Tickets",
        unit: Unit::Emoji("🎟️"),
        ..COINS
    },
    BoardDef {
        key: HIGHERLOWER.key,
        choice: "higherlower",
        label: "Higher or Lower",
        emoji: "🃏",
        value_label: "Best score",
        periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
        ..COINS
    },
];

struct Target {
    /// Set on the boards that count an inventory item.
    item: Option<&'static str>,
    /// Set on the board read from `stat_values`.
    stat: Option<&'static str>,
    /// The first day of the period; `None` for all time.
    bucket: Option<Date>,
    guild: Option<i64>,
}

impl Target {
    fn of(q: &BoardQuery) -> Result<Self, ContractError> {
        let unsupported = ContractError::UnsupportedQuery(q.board.key);
        if !BOARDS.contains(q.board)
            || !q.board.periods.contains(&q.period)
            || (q.period == BoardPeriod::All && q.start.is_some())
        {
            return Err(unsupported);
        }
        let guild = match q.place {
            Place::Server(guild) => Some(as_i64(guild.get())),
            Place::Global => None,
            Place::Channel { .. } => return Err(unsupported),
        };
        let item = match q.board.choice {
            "eggplants" => Some(EGGPLANT.id),
            "lottotickets" => Some(LOTTO_TICKET.id),
            _ => None,
        };
        let stat = (q.board.key == HIGHERLOWER.key).then_some(HIGHERLOWER.key);
        let bucket = q.start.or_else(|| q.period.start(Timestamp::now()));
        Ok(Self { item, stat, bucket, guild })
    }
}

pub struct GamblingBoards;

#[async_trait]
impl BoardProvider for GamblingBoards {
    fn group(&self) -> &'static BoardGroup {
        &GROUP
    }

    fn boards(&self) -> &'static [BoardDef] {
        &BOARDS
    }

    #[expect(
        trivial_casts,
        reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
    )]
    async fn page(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
    ) -> Result<BoardPage, ContractError> {
        let target = Target::of(q)?;
        let window = Window::new(q.page.clamp(1, MAX_PAGE), PAGE_SIZE);
        let entries = sqlx::query!(
            r#"SELECT s.user_id AS "user_id!", s.value AS "value!"
            FROM (
                SELECT user_id, coins AS value, NULL::timestamptz AS reached_at FROM gambling
                WHERE slot = $1 AND $2::text = 'coins'
                UNION ALL
                SELECT user_id, gems, NULL FROM gambling
                WHERE slot = $1 AND $2 = 'gems'
                UNION ALL
                SELECT user_id, quantity, NULL FROM gambling_inventory
                WHERE slot = $1 AND item_id = $3
                UNION ALL
                SELECT user_id, value, reached_at FROM stat_values
                WHERE slot = $1 AND stat = $4 AND guild_id = 0 AND period = $5
                  AND bucket = COALESCE($6::date, '-infinity'::date)
            ) s
            WHERE s.value > 0 AND ($7::bigint IS NULL OR EXISTS (
                SELECT 1 FROM gambling_guild_members m
                WHERE m.slot = $1 AND m.guild_id = $7 AND m.user_id = s.user_id
            ))
            ORDER BY s.value DESC, s.reached_at, s.user_id
            LIMIT $8 OFFSET $9"#,
            q.slot.as_str(),
            q.board.choice,
            target.item,
            target.stat,
            q.period.as_str(),
            target.bucket.map(Date::to_sqlx) as Option<jiff_sqlx::Date>,
            target.guild,
            window.fetch_limit(),
            window.offset()
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Entry {
            subject: Subject::User(UserId::new(as_u64(row.user_id))),
            value: row.value,
            extra: Vec::new(),
            text: None,
            live: false,
        })
        .collect();

        let (entries, has_next) = window.split(entries);
        Ok(BoardPage { entries, has_next })
    }

    #[expect(
        trivial_casts,
        reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
    )]
    async fn rank_of(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        let target = Target::of(q)?;
        let position = sqlx::query_scalar!(
            r#"SELECT ranked.position AS "position!" FROM (
                SELECT s.user_id,
                    ROW_NUMBER() OVER (ORDER BY s.value DESC, s.reached_at, s.user_id) AS position
                FROM (
                    SELECT user_id, coins AS value, NULL::timestamptz AS reached_at FROM gambling
                    WHERE slot = $1 AND $2::text = 'coins'
                    UNION ALL
                    SELECT user_id, gems, NULL FROM gambling
                    WHERE slot = $1 AND $2 = 'gems'
                    UNION ALL
                    SELECT user_id, quantity, NULL FROM gambling_inventory
                    WHERE slot = $1 AND item_id = $3
                    UNION ALL
                    SELECT user_id, value, reached_at FROM stat_values
                    WHERE slot = $1 AND stat = $4 AND guild_id = 0 AND period = $5
                      AND bucket = COALESCE($6::date, '-infinity'::date)
                ) s
                WHERE s.value > 0 AND ($7::bigint IS NULL OR EXISTS (
                    SELECT 1 FROM gambling_guild_members m
                    WHERE m.slot = $1 AND m.guild_id = $7 AND m.user_id = s.user_id
                ))
            ) ranked WHERE ranked.user_id = $8"#,
            q.slot.as_str(),
            q.board.choice,
            target.item,
            target.stat,
            q.period.as_str(),
            target.bucket.map(Date::to_sqlx) as Option<jiff_sqlx::Date>,
            target.guild,
            as_i64(user.get())
        )
        .fetch_optional(pool)
        .await?;
        Ok(position.map(i64::unsigned_abs))
    }
}
