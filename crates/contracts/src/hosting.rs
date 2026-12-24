/// A game that a member can order a server for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOffer {
    pub name: String,
    /// The custom ID of the button that starts the order.
    pub button_id: String,
}

pub trait HostCatalog: Send + Sync {
    /// Matches the exact title, ignoring case and punctuation.
    fn find(&self, title: &str) -> Option<HostOffer>;
}
