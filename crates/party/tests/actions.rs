use std::collections::HashSet;

use party::Rating;
use party::action::{
    ADULT,
    Actions,
    NEKOBOT_BANNED,
    NEKOBOT_IRL,
    NEKOBOT_TYPES,
    NSFWHUB_BANNED,
    NSFWHUB_TYPES,
    Provider,
    SEXCOM_BANNED,
    SEXCOM_TAGS,
    Style,
    TEEN,
    allowed_url,
    available,
    find,
    line,
    matching,
    nekobot_allowed,
    nsfwhub_allowed,
    sexcom_allowed,
    sexcom_media_urls,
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
            assert_eq!(source.style, Style::Anime, "{}", action.name);
        }
    }
}

#[test]
fn style_from_name() {
    assert_eq!(Style::from_name("IRL"), Some(Style::Irl));
    assert_eq!(Style::from_name("anime"), Some(Style::Anime));
    assert_eq!(Style::from_name("x"), None);
    for style in Style::ALL {
        assert_eq!(Style::from_name(style.name()), Some(style));
    }
}

#[test]
fn provider_styles_consistent() {
    for action in TEEN.iter().chain(ADULT) {
        for source in action.sources {
            match source.provider {
                Provider::NekosBest
                | Provider::PurrbotSfw
                | Provider::PurrbotNsfw
                | Provider::NekosLife => {
                    assert_eq!(source.style, Style::Anime, "{}", source.path);
                },
                Provider::NsfwHub | Provider::SexCom => {
                    assert_eq!(source.style, Style::Irl, "{}", source.path);
                },
                Provider::Nekobot => {
                    assert_eq!(
                        source.style == Style::Irl,
                        NEKOBOT_IRL.contains(&source.path),
                        "{}",
                        source.path
                    );
                },
            }
        }
    }
}

#[test]
fn nsfwhub_allowlist_excludes_banned() {
    for banned in NSFWHUB_BANNED {
        assert!(!NSFWHUB_TYPES.contains(&banned));
        assert!(!nsfwhub_allowed(banned));
    }
    assert!(!nsfwhub_allowed("blowjub"));
    for action in ADULT {
        for source in action.sources {
            if source.provider == Provider::NsfwHub {
                assert!(nsfwhub_allowed(source.path), "{}", source.path);
            }
        }
    }
}

#[test]
fn sexcom_allowlist_excludes_banned() {
    assert!(!sexcom_allowed("straight/57"));
    assert!(!sexcom_allowed("gay/57"));
    assert!(!sexcom_allowed("straight/999"));
    assert!(!sexcom_allowed("135"));
    for path in SEXCOM_TAGS {
        let (_, tag) = path.split_once('/').unwrap();
        assert!(!SEXCOM_BANNED.contains(&tag), "{path}");
    }
    for action in ADULT {
        for source in action.sources {
            if source.provider == Provider::SexCom {
                assert!(sexcom_allowed(source.path), "{}", source.path);
            }
        }
    }
}

#[test]
fn sexcom_media_urls_maps_webp() {
    let urls =
        sexcom_media_urls(include_bytes!("fixtures/sexcom_tag.json")).unwrap();
    assert_eq!(urls, [
        "https://imagex1.sx.cdn.live/images/pinporn/2019/04/11/1.gif"
    ]);
    assert!(sexcom_media_urls(b"{}").is_err());
}

#[test]
fn matching_filters_by_style() {
    let irl = matching(Rating::Adult, Some(Style::Irl), "");
    assert!(irl.iter().all(|a| a.has_style(Style::Irl)));
    let names: Vec<&str> = irl.iter().map(|a| a.name).collect();
    assert!(names.contains(&"flash"));
    assert!(names.contains(&"fuck"));
    assert_eq!(matching(Rating::Adult, Some(Style::Irl), "lew").len(), 0);
    assert_eq!(matching(Rating::Adult, Some(Style::Anime), "flash").len(), 0);
}

#[test]
fn source_for_respects_style() {
    let fuck = find(Rating::Adult, "fuck").unwrap();
    for attempt in 0..5 {
        assert!(matches!(
            source_for(fuck, Some(Style::Irl), attempt).unwrap().provider,
            Provider::NsfwHub | Provider::SexCom
        ));
        assert_eq!(
            source_for(fuck, Some(Style::Anime), attempt).unwrap().provider,
            Provider::PurrbotNsfw
        );
    }
    let styles: HashSet<Style> = (0..200)
        .map(|attempt| source_for(fuck, None, attempt).unwrap().style)
        .collect();
    assert_eq!(styles.len(), 2);

    let lewd = find(Rating::Adult, "lewd").unwrap();
    assert!(source_for(lewd, Some(Style::Irl), 0).is_none());

    let flash = find(Rating::Adult, "flash").unwrap();
    for attempt in 0..50 {
        let source = source_for(flash, Some(Style::Irl), attempt).unwrap();
        assert!(flash.sources.contains(&source));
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
    assert_eq!(matching(Rating::Teen, None, "").len(), 25);

    let names: Vec<&str> =
        matching(Rating::Teen, None, "h").into_iter().map(|a| a.name).collect();
    assert_eq!(&names[..5], ["handhold", "handshake", "happy", "highfive", "hug"]);
    let prefixed = names.iter().take_while(|n| n.starts_with('h')).count();
    assert_eq!(prefixed, 5);
    assert!(names[prefixed..].iter().all(|n| n.contains('h')));

    assert_eq!(matching(Rating::Teen, None, "zzz").len(), 0);
    assert_eq!(matching(Rating::Teen, None, "HUG")[0].name, "hug");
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
        (0..3).map(|i| source_for(hug, None, i).unwrap().provider).collect();
    assert_eq!(providers, [
        Provider::NekosBest,
        Provider::PurrbotSfw,
        Provider::NekosBest
    ]);

    let bonk = find(Rating::Teen, "bonk").unwrap();
    for attempt in 0..3 {
        assert_eq!(
            source_for(bonk, None, attempt).unwrap().provider,
            Provider::NekosBest
        );
    }

    let lewd = find(Rating::Adult, "lewd").unwrap();
    for attempt in 0..20 {
        assert!(lewd.sources.contains(&source_for(lewd, None, attempt).unwrap()));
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
        (Provider::NsfwHub, "https://cdn.boob.bot/fuck/1.gif"),
        (Provider::SexCom, "https://imagex1.sx.cdn.live/images/a.gif"),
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
        (Provider::NsfwHub, "https://boob.bot.evil.example/x.gif"),
        (Provider::NsfwHub, "https://nsfwhub.onrender.com/x.gif"),
        (Provider::SexCom, "https://www.sex.com/a.gif"),
        (Provider::SexCom, "https://sx.cdn.live.evil.example/a.gif"),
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
