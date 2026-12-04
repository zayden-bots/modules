use std::collections::HashSet;

use party::Rating;
use party::action::{
    ADULT,
    Actions,
    NEKOBOT_BANNED,
    NEKOBOT_TYPES,
    Provider,
    TEEN,
    allowed_url,
    available,
    find,
    line,
    matching,
    nekobot_allowed,
    source_for,
};
use serenity::all::UserId;

#[test]
fn teen_names_unique_and_templated() {
    let mut names = HashSet::new();
    for action in TEEN.iter().chain(ADULT) {
        assert!(names.insert(action.name), "duplicate {}", action.name);
        assert!(action.template.contains("$actor"), "{}", action.name);
        assert!(action.template.contains("$target"), "{}", action.name);
        assert!(!action.sources.is_empty(), "{}", action.name);
    }
}

#[test]
fn teen_uses_only_sfw_providers() {
    for action in TEEN {
        assert_eq!(
            action.sources[0].provider,
            Provider::NekosBest,
            "{}",
            action.name
        );
        for source in action.sources {
            assert!(
                matches!(
                    source.provider,
                    Provider::NekosBest | Provider::PurrbotSfw
                ),
                "{}",
                action.name
            );
        }
    }
}

#[test]
fn adult_allowlist_excludes_banned() {
    for banned in NEKOBOT_BANNED {
        assert!(!NEKOBOT_TYPES.contains(&banned));
        assert!(!nekobot_allowed(banned));
    }
    assert!(!nekobot_allowed("food"));
    for action in ADULT {
        for source in action.sources {
            if source.provider == Provider::Nekobot {
                assert!(nekobot_allowed(source.path), "{}", source.path);
            }
        }
    }
}

#[test]
fn rating_mapping() {
    assert!(find(Rating::Teen, "hug").is_some());
    for name in ["fuck", "lewd", "flash"] {
        assert!(find(Rating::Teen, name).is_none(), "{name}");
    }
    assert!(find(Rating::Adult, "hug").is_some());
    assert!(find(Rating::Adult, "FUCK").is_some());
    assert_eq!(available(Rating::Teen).count(), 59);
    assert_eq!(available(Rating::Adult).count(), 59 + ADULT.len());
    let teen: HashSet<&str> = available(Rating::Teen).map(|a| a.name).collect();
    for action in ADULT {
        assert!(!teen.contains(action.name), "{}", action.name);
    }
}

#[test]
fn matching_prefix_then_contains() {
    assert_eq!(matching(Rating::Teen, "").len(), 25);

    let names: Vec<&str> =
        matching(Rating::Teen, "h").into_iter().map(|a| a.name).collect();
    assert_eq!(&names[..5], ["handhold", "handshake", "happy", "highfive", "hug"]);
    let prefixed = names.iter().take_while(|n| n.starts_with('h')).count();
    assert_eq!(prefixed, 5);
    assert!(names[prefixed..].iter().all(|n| n.contains('h')));

    assert_eq!(matching(Rating::Teen, "zzz").len(), 0);
    assert_eq!(matching(Rating::Teen, "HUG")[0].name, "hug");
}

#[test]
fn line_renders_mentions() {
    let hug = find(Rating::Teen, "hug").unwrap();
    assert_eq!(line(hug, UserId::new(1), UserId::new(2)), "<@1> hugs <@2>");
}

#[test]
fn source_for_cycles_non_pool() {
    let hug = find(Rating::Teen, "hug").unwrap();
    let providers: Vec<Provider> =
        (0..3).map(|i| source_for(hug, i).unwrap().provider).collect();
    assert_eq!(providers, [
        Provider::NekosBest,
        Provider::PurrbotSfw,
        Provider::NekosBest
    ]);

    let bonk = find(Rating::Teen, "bonk").unwrap();
    for attempt in 0..3 {
        assert_eq!(source_for(bonk, attempt).unwrap().provider, Provider::NekosBest);
    }

    let lewd = find(Rating::Adult, "lewd").unwrap();
    for attempt in 0..20 {
        assert!(lewd.sources.contains(&source_for(lewd, attempt).unwrap()));
    }
}

#[test]
fn allowed_url_checks_host() {
    let ok = [
        (Provider::NekosBest, "https://nekos.best/api/v2/hug/x.gif"),
        (Provider::PurrbotSfw, "https://cdn.purrbot.site/sfw/hug/gif/hug_001.gif"),
        (Provider::PurrbotNsfw, "https://cdn.purrbot.site/sfw/hug/gif/hug_001.gif"),
        (Provider::Nekobot, "https://i0.nekobot.xyz/a.jpg"),
        (Provider::NekosLife, "https://cdn.nekos.life/spank/1.gif"),
    ];
    for (provider, url) in ok {
        assert!(allowed_url(provider, url), "{url}");
    }

    let long = format!("https://nekos.best/{}", "a".repeat(2048));
    let bad = [
        (Provider::NekosBest, "http://nekos.best/x.gif"),
        (Provider::NekosBest, "https://evil.example/x.gif"),
        (Provider::NekosBest, "https://nekos.best.evil.example/x.gif"),
        (Provider::NekosBest, "https://evilnekos.best/x.gif"),
        (Provider::NekosBest, "https://cdn.purrbot.site/x.gif"),
        (Provider::NekosBest, "not a url"),
        (Provider::NekosBest, long.as_str()),
    ];
    for (provider, url) in bad {
        assert!(!allowed_url(provider, url), "{url}");
    }
}

#[test]
fn report_cooldown_blocks_repeat() {
    let actions = Actions::new();
    assert!(actions.try_report(7));
    assert!(!actions.try_report(7));
    assert!(actions.try_report(8));
}
