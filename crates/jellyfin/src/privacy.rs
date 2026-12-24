use contracts::{PrivacyFeature, PrivacyGroup, PrivacySource};

pub static TRIVIA_PRIVACY: PrivacyFeature = PrivacyFeature {
    key: "jellyfin.trivia",
    label: "Trivia about what I watch",
    description: "Trivia may ask people in your servers what you watched lately.",
    group: PrivacyGroup::Other,
    default: false,
};

static FEATURES: [&PrivacyFeature; 1] = [&TRIVIA_PRIVACY];

pub struct JellyfinPrivacy;

impl PrivacySource for JellyfinPrivacy {
    fn features(&self) -> &'static [&'static PrivacyFeature] {
        &FEATURES
    }
}
