use contracts::{StatInfo, StatRef};
use milestones::rules::{self, Added, NewRule};
use serenity::all::GuildId;
use sqlx::{PgExecutor, PgPool};
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;
use zayden_core::as_i64;

pub(crate) const OF: StatRef<'static> =
    StatRef { slot: Slot::Zayden, guild: GuildId::new(10), stat: "party.trivia" };

pub(crate) const NONE: [i64; 0] = [];

pub(crate) const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

pub(crate) const fn info(key: &'static str) -> StatInfo {
    StatInfo {
        key,
        label: "Party trivia",
        prefix: "",
        suffix: " points",
        flag: false,
    }
}

/// Without a default application no task is queued.
pub(crate) async fn register_apps(pool: &PgPool) -> sqlx::Result<()> {
    for (slot, id) in [(Slot::Zayden, 1_001_i64), (Slot::Maria, 1_002)] {
        sqlx::query!(
            "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
             VALUES ($1, $2, 'default', $1, $2)",
            id,
            slot.as_str()
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub(crate) async fn add_rule(
    pool: &PgPool,
    of: StatRef<'static>,
    threshold: i64,
    role: i64,
    sticky: bool,
) -> sqlx::Result<i64> {
    let stat = info(of.stat);
    let rule = NewRule { stat: &stat, threshold, role_id: role, sticky };
    let mut conn = pool.acquire().await?;
    let guild = as_i64(of.guild.get());
    match rules::add(&mut conn, guild, of.slot, &rule, BY).await? {
        Added::Saved(id) => Ok(id),
        refused @ (Added::Exists | Added::Full) => {
            Err(sqlx::Error::Protocol(format!("rule not saved: {refused:?}")))
        },
    }
}

/// The milestone roles a member holds in the guild and slot of `of`.
pub(crate) async fn roles_of(
    db: impl PgExecutor<'_>,
    of: StatRef<'_>,
    user: i64,
) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT role_id FROM role_grants
         WHERE guild_id = $1 AND slot = $2 AND user_id = $3 AND source = 'milestone'
         ORDER BY role_id",
        as_i64(of.guild.get()),
        of.slot.as_str(),
        user
    )
    .fetch_all(db)
    .await
}
