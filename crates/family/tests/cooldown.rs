use family::TreeQuota;
use family::commands::is_tree;
use family::tree::TREE_COOLDOWN;
use serenity::all::CommandDataOption;
use zayden_app::entitlement::Tier;

#[test]
fn tree_cooldown_matches_the_tier_quotas() {
    for (tier, quota) in [
        (Tier::Free, TreeQuota::FREE),
        (Tier::Pro, TreeQuota::PRO),
        (Tier::Ultra, TreeQuota::ULTRA),
    ] {
        assert_eq!(TREE_COOLDOWN.period_for(tier), quota.cooldown);
    }
}

#[test]
fn only_the_tree_subcommand_is_detected() {
    let options = |json: &str| -> Vec<CommandDataOption> {
        serde_json::from_str(json).unwrap()
    };

    assert!(is_tree(&options(r#"[{"name":"tree","type":1,"options":[]}]"#)));
    assert!(!is_tree(&options(r#"[{"name":"marry","type":1,"options":[]}]"#)));
    assert!(!is_tree(&[]));
}
