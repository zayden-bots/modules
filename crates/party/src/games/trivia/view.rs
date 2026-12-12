use jiff::Timestamp;
use sqlx::PgPool;

use super::render::{Rendered, render_question, render_reveal};
use crate::error::Result;
use crate::state::PartyState;
use crate::trivia::{Round, store};

pub(crate) async fn latest_view(
    state: &PartyState,
    pool: &PgPool,
    round: &Round,
) -> Result<Rendered> {
    let latest = store::latest_round(pool, round.session_id).await?;
    if latest.is_open(Timestamp::now()) {
        let answered = store::answer_count(pool, latest.id).await?;
        Ok(render_question(state, &latest, answered))
    } else {
        let answers = store::answers(pool, latest.id).await?;
        let scores = store::session_scores(pool, latest.session_id, 10).await?;
        Ok(render_reveal(state, &latest, &answers, &scores))
    }
}
