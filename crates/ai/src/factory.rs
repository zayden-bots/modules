use secrecy::ExposeSecret;
use zayden_app::entitlement::Tier;
use zayden_app::state::AppState;

use crate::Error;
use crate::openai::AiClient;

#[derive(Clone, Copy)]
pub enum Purpose {
    Chat(Tier),
    Structured,
}

#[must_use]
pub const fn model_for<'a>(
    purpose: Purpose,
    base: &'a str,
    pro: &'a str,
    structured: &'a str,
) -> &'a str {
    match purpose {
        Purpose::Chat(Tier::Free) => base,
        Purpose::Chat(Tier::Pro | Tier::Ultra) => pro,
        Purpose::Structured => structured,
    }
}

#[must_use]
pub fn model(app: &AppState, purpose: Purpose) -> &str {
    model_for(purpose, &app.ai_model, &app.ai_model_pro, &app.ai_model_structured)
}

pub fn client(app: &AppState, purpose: Purpose) -> Result<AiClient, Error> {
    AiClient::new(
        app.ai_provider_key.expose_secret(),
        &app.ai_api_endpoint,
        model(app, purpose),
    )
}
