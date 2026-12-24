use std::collections::BTreeSet;

use futures::StreamExt;
use zayden_graphics::{Overlay, avatar};

use crate::tree::AVATAR_FETCH_CONCURRENCY;
use crate::tree::model::{FamilyGraph, NodeIdx};
use crate::tree::svg::AvatarSlot;

#[must_use]
pub fn selection(graph: &FamilyGraph) -> BTreeSet<NodeIdx> {
    if graph.is_empty() {
        return BTreeSet::new();
    }

    BTreeSet::from([graph.focus])
}

async fn one(
    http: &reqwest::Client,
    slot: AvatarSlot,
    hash: Option<String>,
) -> Option<Overlay> {
    let user_id = u64::try_from(slot.id).ok()?;
    let pixmap = avatar::fetch(http, user_id, hash.as_deref(), slot.size).await?;

    Some(Overlay { pixmap, x: slot.x, y: slot.y })
}

pub async fn fetch(
    http: &reqwest::Client,
    slots: &[AvatarSlot],
    hashes: &[(i64, Option<String>)],
) -> Vec<Overlay> {
    futures::stream::iter(slots.iter().copied().map(|slot| {
        let hash = hashes
            .iter()
            .find(|(id, _)| *id == slot.id)
            .and_then(|(_, hash)| hash.clone());

        async move { one(http, slot, hash).await }
    }))
    .buffer_unordered(AVATAR_FETCH_CONCURRENCY)
    .filter_map(|overlay| async move { overlay })
    .collect()
    .await
}
