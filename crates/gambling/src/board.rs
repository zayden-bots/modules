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
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_core::paginate::{PAGE_SIZE, Window};
use zayden_core::{as_i64, as_u64};

use crate::shop::{EGGPLANT, LOTTO_TICKET};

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

static BOARDS: [BoardDef; 6] = [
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
        key: "gambling.higherlower",
        choice: "higherlower",
        label: "Higher or Lower",
        emoji: "🃏",
        value_label: "Best score",
        ..COINS
    },
    BoardDef {
        key: "gambling.weekly_higherlower",
        choice: "weekly_higherlower",
        label: "Weekly Higher or Lower",
        emoji: "📅",
        value_label: "Best score",
        ..COINS
    },
];

struct Target {
    /// Set on the boards that count an inventory item.
    item: Option<&'static str>,
    guild: Option<i64>,
}

impl Target {
    fn of(q: &BoardQuery) -> Result<Self, ContractError> {
        let unsupported = ContractError::UnsupportedQuery(q.board.key);
        if !BOARDS.contains(q.board) || !q.board.periods.contains(&q.period) {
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
        Ok(Self { item, guild })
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
                SELECT user_id, coins AS value FROM gambling
                WHERE slot = $1 AND $2::text = 'coins'
                UNION ALL
                SELECT user_id, gems FROM gambling
                WHERE slot = $1 AND $2 = 'gems'
                UNION ALL
                SELECT user_id, quantity FROM gambling_inventory
                WHERE slot = $1 AND item_id = $3
                UNION ALL
                SELECT user_id, higher_or_lower_score FROM gambling_stats
                WHERE slot = $1 AND $2 = 'higherlower'
                UNION ALL
                SELECT user_id, weekly_higher_or_lower_score FROM gambling_stats
                WHERE slot = $1 AND $2 = 'weekly_higherlower'
            ) s
            WHERE s.value > 0 AND ($4::bigint IS NULL OR EXISTS (
                SELECT 1 FROM gambling_guild_members m
                WHERE m.slot = $1 AND m.guild_id = $4 AND m.user_id = s.user_id
            ))
            ORDER BY s.value DESC, s.user_id
            LIMIT $5 OFFSET $6"#,
            q.slot.as_str(),
            q.board.choice,
            target.item,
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
            live: false,
        })
        .collect();

        let (entries, has_next) = window.split(entries);
        Ok(BoardPage { entries, has_next })
    }

    async fn rank_of(
        &self,
        pool: &PgPool,
        q: &BoardQuery,
        user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        let target = Target::of(q)?;
        let position = sqlx::query_scalar!(
            r#"SELECT ranked.position AS "position!" FROM (
                SELECT s.user_id, ROW_NUMBER() OVER (ORDER BY s.value DESC, s.user_id) AS position
                FROM (
                    SELECT user_id, coins AS value FROM gambling
                    WHERE slot = $1 AND $2::text = 'coins'
                    UNION ALL
                    SELECT user_id, gems FROM gambling
                    WHERE slot = $1 AND $2 = 'gems'
                    UNION ALL
                    SELECT user_id, quantity FROM gambling_inventory
                    WHERE slot = $1 AND item_id = $3
                    UNION ALL
                    SELECT user_id, higher_or_lower_score FROM gambling_stats
                    WHERE slot = $1 AND $2 = 'higherlower'
                    UNION ALL
                    SELECT user_id, weekly_higher_or_lower_score FROM gambling_stats
                    WHERE slot = $1 AND $2 = 'weekly_higherlower'
                ) s
                WHERE s.value > 0 AND ($4::bigint IS NULL OR EXISTS (
                    SELECT 1 FROM gambling_guild_members m
                    WHERE m.slot = $1 AND m.guild_id = $4 AND m.user_id = s.user_id
                ))
            ) ranked WHERE ranked.user_id = $5"#,
            q.slot.as_str(),
            q.board.choice,
            target.item,
            target.guild,
            as_i64(user.get())
        )
        .fetch_optional(pool)
        .await?;
        Ok(position.map(i64::unsigned_abs))
    }
}
