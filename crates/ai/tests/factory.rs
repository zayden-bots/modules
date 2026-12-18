use ai::factory::{Purpose, model_for};
use zayden_app::entitlement::Tier;

#[test]
fn chat_free_uses_base_model() {
    assert_eq!(model_for(Purpose::Chat(Tier::Free), "b", "p", "s"), "b");
}

#[test]
fn chat_paid_uses_pro_model() {
    assert_eq!(model_for(Purpose::Chat(Tier::Pro), "b", "p", "s"), "p");
    assert_eq!(model_for(Purpose::Chat(Tier::Ultra), "b", "p", "s"), "p");
}

#[test]
fn structured_uses_structured_model() {
    assert_eq!(model_for(Purpose::Structured, "b", "p", "s"), "s");
}
