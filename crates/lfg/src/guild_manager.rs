use serenity::all::GuildId;
use zayden_app::state::AppState;
use zayden_core::as_i64;

use crate::modals::create::GuildRow;

impl GuildRow {
    pub async fn get(app: &AppState, id: GuildId) -> sqlx::Result<Option<Self>> {
        let row = app.settings.lfg.try_get(as_i64(id.get())).await?;

        Ok(row.map(|row| Self {
            lfg_channel_id: row.lfg_channel_id,
            lfg_role_id: row.lfg_role_id,
            lfg_scheduled_thread_id: row.lfg_scheduled_thread_id,
        }))
    }
}
