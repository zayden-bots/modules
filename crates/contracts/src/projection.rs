use async_trait::async_trait;
use sqlx::PgConnection;

use crate::ContractError;

/// Totals a module keeps in its own table and adds up again from the ledger's daily
/// sums.
#[async_trait]
pub trait Projection: Send + Sync {
    fn name(&self) -> &'static str;

    /// The ledger stats it is built from. None of them is in `stat_values`.
    fn stats(&self) -> &'static [&'static str];

    /// Locks the table, which writers change before the ledger, and makes it match;
    /// returns the rows changed.
    async fn rebuild(&self, conn: &mut PgConnection) -> Result<u64, ContractError>;
}
