use std::sync::Arc;

use crate::error::{JellyfinError, Result};
use crate::runtime::JellyfinRuntime;
use crate::transport::playback::model::RecentPlay;

const HISTORY_LIMIT: i64 = 40;

pub async fn own_history(
    runtime: &Arc<JellyfinRuntime>,
    jellyfin_user_id: &str,
) -> Result<Vec<RecentPlay>> {
    if let Some(cached) = runtime.caches.recent_plays.get(jellyfin_user_id).await {
        return Ok(cached);
    }

    let plays = runtime
        .playback
        .recent_plays(jellyfin_user_id, HISTORY_LIMIT)
        .await
        .map_err(JellyfinError::from)?;

    runtime
        .caches
        .recent_plays
        .insert(jellyfin_user_id.to_owned(), plays.clone())
        .await;

    Ok(plays)
}
