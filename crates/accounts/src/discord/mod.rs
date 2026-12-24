use std::sync::Arc;

use async_trait::async_trait;
use contracts::ProfileSection;
use zayden_core::{CapabilityBuilder, Module, OverlapError, RegistryBuilder};

mod command;
mod components;

use command::{Link, Links, Unlink};
use components::{UnlinkCancel, UnlinkConfirm};

use crate::AccountsSection;

pub struct AccountsModule {
    dashboard_url: Arc<str>,
}

impl AccountsModule {
    #[must_use]
    pub const fn new(dashboard_url: Arc<str>) -> Self {
        Self { dashboard_url }
    }
}

#[async_trait]
impl Module for AccountsModule {
    fn id(&self) -> &'static str {
        "accounts"
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn ProfileSection>("accounts", Arc::new(AccountsSection));
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(Link { dashboard_url: Arc::clone(&self.dashboard_url) })
            .add_command(Unlink)
            .add_component(UnlinkConfirm)?
            .add_component(UnlinkCancel)?
            .add_fragment(Links {
                dashboard_url: Arc::clone(&self.dashboard_url),
            })?;

        Ok(())
    }
}
