use std::sync::Arc;

use async_trait::async_trait;
use contracts::{Kinship, ProfileSection};
use zayden_core::{CapabilityBuilder, Module, OverlapError, RegistryBuilder};

mod command;
mod components;

use command::Family;
use components::{AdoptAccept, AdoptDecline, MarryAccept, MarryDecline};

use crate::{FamilyKinship, FamilySection};

pub struct FamilyModule;

impl FamilyModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for FamilyModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for FamilyModule {
    fn id(&self) -> &'static str {
        "family"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(Family)
            .add_component(MarryAccept)?
            .add_component(MarryDecline)?
            .add_component(AdoptAccept)?
            .add_component(AdoptDecline)?;
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn Kinship>("family", Arc::new(FamilyKinship));
        caps.offer::<dyn ProfileSection>("family", Arc::new(FamilySection));
    }
}
