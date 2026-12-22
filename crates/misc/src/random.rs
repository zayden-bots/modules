use async_trait::async_trait;
use contracts::umbrella::FUN;
use rand::rng;
use rand::seq::IndexedRandom;
use serenity::all::{
    CommandOptionType,
    CreateCommandOption,
    CreateEmbed,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    ResolvedValue,
};
use tracing::debug;
use zayden_core::{CommandFragment, HandlerError, InvocationCtx, Umbrella};

const OPTIONS: u8 = 25;
const REQUIRED: u8 = 2;

pub(super) struct Random;

#[async_trait]
impl CommandFragment for Random {
    fn umbrella(&self) -> &'static Umbrella {
        &FUN
    }

    fn module(&self) -> Option<&'static str> {
        Some("misc")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        (1..=OPTIONS).fold(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "random",
                "Pick one of up to 25 options.",
            ),
            |command, number| {
                command.add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::String,
                        number.to_string(),
                        format!("Option {number}"),
                    )
                    .required(number <= REQUIRED),
                )
            },
        )
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();

        let pick = {
            let mut rng = rng();
            options.choose(&mut rng).and_then(|option| {
                if let ResolvedValue::String(v) = option.value {
                    Some((option.name.to_string(), v.to_string()))
                } else {
                    None
                }
            })
        };
        let Some((option_name, value)) = pick else {
            debug!("no random options provided; nothing to pick from");
            return Ok(());
        };

        let embed =
            CreateEmbed::new().description(format!("{option_name}: {value}"));

        cx.interaction
            .create_response(
                &cx.ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new().embed(embed),
                ),
            )
            .await?;

        Ok(())
    }
}
