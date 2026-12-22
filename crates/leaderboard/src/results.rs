use contracts::BoardPeriod;
use jiff::civil::Date;
use jiff_sqlx::ToSqlx;
use sqlx::PgConnection;
use zayden_app::applications::Slot;

/// What was won, and where.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Contest<'a> {
    pub rule: &'a str,
    pub start: Date,
    /// `None` when members of every server compete.
    pub guild: Option<i64>,
    pub slot: Slot,
    pub board: &'a str,
    pub period: BoardPeriod,
}

/// Keeps the winners, best first, with their values.
#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
)]
pub(crate) async fn store(
    conn: &mut PgConnection,
    contest: Contest<'_>,
    winners: impl Iterator<Item = (i64, i64)>,
) -> sqlx::Result<()> {
    let (users, values): (Vec<_>, Vec<_>) = winners.unzip();
    sqlx::query!(
        "INSERT INTO podium_results
             (rule, period_start, place, guild_id, slot, board, period, user_id, value)
         SELECT $1, $2, w.place, $3, $4, $5, $6, w.user_id, w.value
         FROM UNNEST($7::bigint[], $8::bigint[])
             WITH ORDINALITY AS w (user_id, value, place)",
        contest.rule,
        contest.start.to_sqlx() as jiff_sqlx::Date,
        contest.guild,
        contest.slot.as_str(),
        contest.board,
        contest.period.as_str(),
        &users,
        &values
    )
    .execute(conn)
    .await?;
    Ok(())
}
