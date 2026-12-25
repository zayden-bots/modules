use async_trait::async_trait;
use serenity::all::{
    CommandInteraction,
    CreateCommandOption,
    FullEvent,
    GuildCreateGuild,
    GuildId,
    UserId,
};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_core::{
    AutocompleteCtx,
    CommandFragment,
    CommandMetadata,
    Cooldown,
    HandlerError,
    InvocationCtx,
    Umbrella,
    as_i64,
};

/// Users without a `gambling` row are skipped.
pub async fn seen(
    conn: &mut PgConnection,
    slot: Slot,
    guild: GuildId,
    user_ids: &[i64],
) -> sqlx::Result<()> {
    let guild_id = as_i64(guild.get());
    ensure_guild(&mut *conn, guild_id).await?;
    sqlx::query!(
        "INSERT INTO gambling_guild_members (slot, guild_id, user_id)
        SELECT g.slot, $2, g.user_id
        FROM gambling g
        WHERE g.slot = $1 AND g.user_id = ANY($3)
        ON CONFLICT DO NOTHING",
        slot.as_str(),
        guild_id,
        user_ids
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn left(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: UserId,
) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM gambling_guild_members
        WHERE slot = $1 AND guild_id = $2 AND user_id = $3",
        slot.as_str(),
        as_i64(guild.get()),
        as_i64(user.get())
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn on_event(
    pool: &PgPool,
    slot: Slot,
    ev: &FullEvent,
) -> sqlx::Result<()> {
    if let FullEvent::GuildCreate {
        guild: GuildCreateGuild::Available(guild), ..
    } = ev
    {
        let user_ids: Vec<_> = guild
            .members
            .iter()
            .map(|member| as_i64(member.user.id.get()))
            .collect();
        seen(&mut *pool.acquire().await?, slot, guild.id, &user_ids).await?;
    } else if let FullEvent::GuildMemberAddition { new_member, .. } = ev {
        seen_one(pool, slot, new_member.guild_id, new_member.user.id).await?;
    } else if let FullEvent::GuildMemberRemoval { guild_id, user, .. } = ev {
        left(pool, slot, *guild_id, user.id).await?;
    }
    Ok(())
}

/// Records the caller of a successful `run` and returns `run` unchanged; a
/// failed write is only logged.
pub async fn after_run(
    pool: &PgPool,
    slot: Slot,
    guild: Option<GuildId>,
    user: UserId,
    run: Result<(), HandlerError>,
) -> Result<(), HandlerError> {
    if run.is_ok()
        && let Some(guild) = guild
        && let Err(error) = seen_one(pool, slot, guild, user).await
    {
        tracing::warn!(
            ?error,
            guild_id = %guild,
            user_id = %user,
            "failed to record a gambling guild member"
        );
    }
    run
}

async fn seen_one(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: UserId,
) -> sqlx::Result<()> {
    seen(&mut *pool.acquire().await?, slot, guild, &[as_i64(user.get())]).await
}

/// Runs a fragment, then records its caller as a member of the guild.
pub struct Seen<F>(pub F);

#[async_trait]
impl<F: CommandFragment> CommandFragment for Seen<F> {
    fn umbrella(&self) -> &'static Umbrella {
        self.0.umbrella()
    }

    fn group(&self) -> Option<&'static str> {
        self.0.group()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        self.0.definition()
    }

    fn module(&self) -> Option<&'static str> {
        self.0.module()
    }

    fn metadata(&self) -> CommandMetadata {
        self.0.metadata()
    }

    fn cooldown(&self, interaction: &CommandInteraction) -> Option<Cooldown> {
        self.0.cooldown(interaction)
    }

    async fn autocomplete(
        &self,
        cx: &AutocompleteCtx<'_>,
    ) -> Result<(), HandlerError> {
        self.0.autocomplete(cx).await
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let run = self.0.run(cx).await;
        let interaction = cx.interaction;
        after_run(
            &cx.app.db,
            cx.me.slot,
            interaction.guild_id,
            interaction.user().id,
            run,
        )
        .await
    }
}
