use sqlx::PgPool;
use zayden_core::Capabilities;

use crate::app::app;

/// No capabilities at all.
pub(crate) fn caps(pool: &PgPool) -> Capabilities {
    Capabilities::empty(app(pool))
}
