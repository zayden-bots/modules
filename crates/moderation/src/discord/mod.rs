use async_trait::async_trait;
use serenity::all::Permissions;
use zayden_core::{CommandMetadata, Module, OverlapError, RegistryBuilder};

mod infraction;
mod logs;
mod restrict;
mod rules;

use infraction::Infraction;
use logs::{Logs, LogsPager};
use restrict::Restrict;
use rules::RulesCommand;

fn moderator_metadata() -> CommandMetadata {
    CommandMetadata {
        required_perms: Permissions::MODERATE_MEMBERS,
        ..CommandMetadata::default()
    }
}

pub struct ModerationModule;

impl ModerationModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for ModerationModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for ModerationModule {
    fn id(&self) -> &'static str {
        "moderation"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(Infraction)?
            .add_fragment(Logs)?
            .add_fragment(Restrict)?
            .add_fragment(RulesCommand)?
            .add_component(LogsPager)?;
        Ok(())
    }
}
