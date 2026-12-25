use serenity::all::{
    CommandInteraction,
    Context,
    EditInteractionResponse,
    ResolvedOption,
    ResolvedValue,
};
use sqlx::PgPool;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::RuntimeState;

use crate::commands::inventory::InventoryManager;
use crate::shop::shop_response;
use crate::{Result, ShopManager, ShopPage, ShopRow};

pub async fn list(
    ctx: &Context,
    interaction: &CommandInteraction,
    pool: &PgPool,
    slot: Slot,
    options: &[ResolvedOption<'_>],
) -> Result<()> {
    let page = match options.first().map(|opt| &opt.value) {
        Some(ResolvedValue::String(page)) => {
            page.parse::<ShopPage>().unwrap_or(ShopPage::Item)
        },
        _ => ShopPage::Item,
    };

    let row = ShopManager::buy_row(pool, slot, interaction.user().id)
        .await?
        .unwrap_or_else(|| ShopRow::new(interaction.user().id));

    let inventory =
        InventoryManager::inventory_items(pool, slot, interaction.user().id).await?;

    let emojis = {
        let data_lock = ctx.data::<RwLock<RuntimeState>>();
        let data = data_lock.read().await;
        data.emojis()
    };

    let title = format!("{page} Shop");

    let (embed, components) =
        shop_response(&emojis, &row, &inventory, Some(&title), 0)?;

    interaction
        .edit_response(
            &ctx.http,
            EditInteractionResponse::new().embed(embed).components(vec![components]),
        )
        .await?;

    Ok(())
}
