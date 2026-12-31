use logging::audit;
use serde_json::{Value, json};
use serenity::all::GuildId;
use serenity::all::audit_log::AuditLogEntry;
use zayden_app::mod_log::Source;
use zayden_core::limits;

const GUILD: GuildId = GuildId::new(1_000);
const STAFF: &str = "7";
/// 2026-01-01 00:00:00 UTC, as Discord counts it.
const NEW_YEAR: u64 = (1_767_225_600_000 - 1_420_070_400_000) << 22;

/// An entry as Discord sends it, with `fields` on top.
#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
fn audited(action: u16, fields: &Value) -> AuditLogEntry {
    let mut entry = json!({
        "id": NEW_YEAR.to_string(),
        "action_type": action,
        "user_id": STAFF,
        "target_id": "50",
        "changes": [],
    });
    let entry_fields = entry.as_object_mut().expect("an object");
    entry_fields.extend(fields.as_object().expect("an object").clone());
    serde_json::from_value(entry).expect("an audit log entry")
}

/// The source, the title and the text of what gets logged.
fn logged(action: u16, fields: &Value) -> Option<(Source, String, String)> {
    let (source, entry) = audit::entry(GUILD, &audited(action, fields))?;
    let embed = serde_json::to_value(entry.embed()).ok()?;
    let part = |name: &str| Some(embed.get(name)?.as_str()?.to_owned());
    assert_eq!(part("timestamp")?, "2026-01-01T00:00:00Z", "{embed}");
    Some((source, part("title")?, part("description")?))
}

#[track_caller]
fn check(action: u16, fields: &Value, source: Source, title: &str, text: &str) {
    let expected = Some((source, title.to_owned(), text.to_owned()));
    assert_eq!(logged(action, fields), expected);
}

#[test]
fn a_changed_channel_shows_the_old_and_the_new_values() {
    let changes = json!({ "changes": [
        { "key": "name", "old_value": "chat", "new_value": "off_topic" },
        { "key": "topic", "new_value": "Be\n**nice**" },
        { "key": "nsfw", "old_value": false, "new_value": true },
        { "key": "rate_limit_per_user", "old_value": 0, "new_value": 21600 },
        { "key": "parent_id", "old_value": "60", "new_value": null },
        { "key": "bitrate", "old_value": 64000, "new_value": 96000 },
        { "key": "type", "old_value": 0, "new_value": 5 },
        { "key": "available_tags", "old_value": [], "new_value": [] },
        { "key": "flags", "old_value": 0, "new_value": 16 },
        { "key": "brand_new_thing", "new_value": { "a": 1 } },
    ]});
    check(
        11,
        &changes,
        Source::Server,
        "Channel changed",
        "**Channel:** <#50> (`50`)\n**By:** <@7> (`7`)\n\n\
         **Name:** chat → off\\_topic\n\
         **Topic:** none → Be \\*\\*nice\\*\\*\n\
         **Age-restricted:** off → on\n\
         **Slowmode:** off → 6 hours\n\
         **Category:** <#60> → none\n\
         **Bitrate:** 64 kbps → 96 kbps\n\
         **Type:** text → announcement\n\
         **Forum tags:** changed\n\
         **brand new thing:** set",
    );
}

#[test]
fn a_new_or_deleted_thing_shows_its_name_and_facts() {
    let channel = json!([
        { "key": "id", "new_value": "50" },
        { "key": "name", "new_value": "lounge" },
        { "key": "type", "new_value": 2 },
        { "key": "permission_overwrites", "new_value": [
            { "id": "1000", "type": 0, "allow": "0", "deny": "1024" },
            { "id": "90", "type": 0, "allow": "3072", "deny": "0" },
            { "id": "7", "type": 1, "allow": "1024", "deny": "2048" },
            { "id": "8", "type": 1, "allow": "0", "deny": "0" },
        ]},
        { "key": "bitrate", "new_value": 64000 },
    ]);
    check(
        10,
        &json!({ "changes": channel }),
        Source::Server,
        "Channel created",
        "**Channel:** <#50> lounge (`50`)\n**By:** <@7> (`7`)\n\n**Type:** voice\n\
         @everyone: denied View Channel\n\
         <@&90> (`90`): allowed View Channel, Send Messages\n\
         <@7> (`7`): allowed View Channel; denied Send Messages",
    );
    let role = json!([
        { "key": "name", "old_value": "Mods" },
        { "key": "permissions", "old_value": "8" },
    ]);
    check(
        32,
        &json!({ "changes": role, "reason": "Not needed" }),
        Source::Server,
        "Role deleted",
        "**Role:** Mods (`50`)\n**By:** <@7> (`7`)\n**Reason:** Not needed\n\n\
         **Permissions:** Administrator",
    );
    let invite = json!([
        { "key": "code", "new_value": "abc" },
        { "key": "channel_id", "new_value": "60" },
        { "key": "inviter_id", "new_value": STAFF },
        { "key": "role_ids", "new_value": ["90"] },
        { "key": "max_age", "new_value": 0 },
        { "key": "max_uses", "new_value": 5 },
        { "key": "temporary", "new_value": false },
    ]);
    check(
        40,
        &json!({ "target_id": null, "changes": invite }),
        Source::Server,
        "Invite created",
        "**Code:** abc\n**By:** <@7> (`7`)\n\n**Channel:** <#60>\n\
         **Gives the roles:** <@&90>\n**Expires after:** never\n**Uses:** 5\n**Only for one visit:** off",
    );
    let app = json!([
        { "key": "name", "new_value": "Dyno" },
        { "key": "type", "new_value": "discord" },
    ]);
    check(
        80,
        &json!({ "changes": app }),
        Source::Server,
        "App added",
        "**App:** Dyno (`50`)\n**By:** <@7> (`7`)\n\n**Type:** discord",
    );
}

#[test]
fn a_role_shows_which_permissions_it_got_and_lost() {
    let ban_and_kick = (4 | 2).to_string();
    let kick_and_manage = (2 | 32).to_string();
    check(
        31,
        &json!({ "changes": [
            { "key": "permissions", "old_value": ban_and_kick, "new_value": kick_and_manage },
            { "key": "color", "old_value": 0, "new_value": 255 },
        ]}),
        Source::Server,
        "Role changed",
        "**Role:** <@&50> (`50`)\n**By:** <@7> (`7`)\n\n\
         **Permissions added:** Manage Guild\n\
         **Permissions removed:** Ban Members\n\
         **Colour:** none → #0000ff",
    );
    let unknown = (1_u64 << 60).to_string();
    let (_, _, text) = logged(
        31,
        &json!({ "changes": [
            { "key": "permissions", "old_value": "0", "new_value": unknown },
        ]}),
    )
    .unwrap();
    assert!(text.ends_with("\n\n**Permissions:** changed"), "{text}");
}

#[test]
fn channel_permissions_say_for_whom_and_what() {
    let (view, send, connect) = (1024, 2048, 1_048_576);
    let changes = json!([
        { "key": "allow", "old_value": connect.to_string(), "new_value": view.to_string() },
        { "key": "deny", "old_value": view.to_string(), "new_value": send.to_string() },
    ]);
    for (options, whose) in [
        (
            json!({ "id": "1000", "type": "0", "role_name": "@everyone" }),
            "@everyone",
        ),
        (json!({ "id": "90", "type": "0", "role_name": "Mods" }), "<@&90> (`90`)"),
        (json!({ "id": "90", "type": "1" }), "<@90> (`90`)"),
    ] {
        let text = format!(
            "**Channel:** <#50> (`50`)\n**For:** {whose}\n**By:** <@7> (`7`)\n\n\
             **Allowed:** View Channel\n**Denied:** Send Messages\n\
             **Back to default:** Connect"
        );
        check(
            14,
            &json!({ "changes": changes, "options": options }),
            Source::Server,
            "Channel permissions changed",
            &text,
        );
    }
}

#[test]
fn command_permissions_say_who_can_use_the_app() {
    let permission = |id: &str, kind: u8, on: bool| json!({ "id": id, "type": kind, "permission": on });
    check(
        121,
        &json!({ "options": { "application_id": "300" }, "changes": [
            { "key": "1000", "new_value": permission("1000", 1, false) },
            { "key": "90", "old_value": permission("90", 1, false), "new_value": permission("90", 1, true) },
            { "key": "999", "old_value": permission("999", 3, true) },
        ]}),
        Source::Server,
        "Command permissions changed",
        "**App:** <@300> (`300`)\n**Command:** `50`\n**By:** <@7> (`7`)\n\n\
         @everyone: not set → denied\n<@&90> (`90`): denied → allowed\n\
         All channels: allowed → not set",
    );
}

#[test]
fn kicks_bans_and_timeouts_name_the_member() {
    for (action, title) in
        [(20, "Member kicked"), (22, "Member banned"), (23, "Ban lifted")]
    {
        check(
            action,
            &json!({ "reason": "Spam\n**By:** <@1>" }),
            Source::Members,
            title,
            "**Member:** <@50> (`50`)\n**By:** <@7> (`7`)\n\
             **Reason:** Spam \\*\\*By:\\*\\* <@1\\>",
        );
    }

    let key = "communication_disabled_until";
    // A moment before the hour is over.
    let until = "2026-01-01T00:59:59.700000+00:00";
    check(
        24,
        &json!({ "changes": [{ "key": key, "new_value": until }] }),
        Source::Members,
        "Member timed out",
        "**Member:** <@50> (`50`)\n**Lasts:** 1 hour\n\
         **Until:** <t:1767229199:f>\n**By:** <@7> (`7`)",
    );
    check(
        24,
        &json!({ "changes": [{ "key": key, "old_value": until }] }),
        Source::Members,
        "Timeout lifted",
        "**Member:** <@50> (`50`)\n**By:** <@7> (`7`)",
    );
}

#[test]
fn only_staff_changes_to_a_nickname_are_logged() {
    let nick = json!([{ "key": "nick", "old_value": "Ann", "new_value": "Bob" }]);
    check(
        24,
        &json!({ "changes": nick }),
        Source::Members,
        "Member changed",
        "**Member:** <@50> (`50`)\n**By:** <@7> (`7`)\n\n**Nickname:** Ann → Bob",
    );
    assert_eq!(logged(24, &json!({ "target_id": STAFF, "changes": nick })), None);
}

#[test]
fn roles_that_staff_give_themselves_are_logged() {
    check(
        25,
        &json!({ "target_id": STAFF, "changes": [
            { "key": "$add", "new_value": [{ "id": "90", "name": "*Admin*" }] },
            { "key": "$remove", "new_value": [{ "id": "91", "name": "Mod" }] },
        ]}),
        Source::Members,
        "Member's roles changed",
        "**Member:** <@7> (`7`)\n**By:** <@7> (`7`)\n\n\
         **Added:** <@&90> \\*Admin\\*\n**Removed:** <@&91> Mod",
    );
}

#[test]
fn staff_who_move_someone_are_named_but_the_member_cant_be() {
    let hint = "-# Discord doesn't say which member, or when the same person does it \
                again right after.";
    check(
        26,
        &json!({ "target_id": null, "options": { "channel_id": "60", "count": "1" } }),
        Source::Voice,
        "Member moved by staff",
        &format!("**By:** <@7> (`7`)\n**To:** <#60> (`60`)\n\n{hint}"),
    );
    check(
        27,
        &json!({ "target_id": null, "options": { "count": "1" } }),
        Source::Voice,
        "Member disconnected by staff",
        &format!("**By:** <@7> (`7`)\n\n{hint}"),
    );
}

#[test]
fn a_prune_says_how_many_members_it_removed() {
    check(
        21,
        &json!({
            "target_id": null,
            "options": { "delete_member_days": "30", "members_removed": "12" },
        }),
        Source::Members,
        "Inactive members kicked",
        "**Members:** 12\n**Days without a visit:** 30\n**By:** <@7> (`7`)",
    );
}

#[test]
fn staff_who_delete_or_pin_messages_are_named() {
    check(
        72,
        &json!({ "options": { "channel_id": "60", "count": "1" } }),
        Source::Messages,
        "Message deleted by staff",
        "**Author:** <@50> (`50`)\n**Channel:** <#60> (`60`)\n**By:** <@7> (`7`)\n\n\
         -# Discord doesn't say when the same person deletes more messages of this \
         author right after.",
    );
    check(
        73,
        &json!({ "target_id": "60", "options": { "count": "12" }, "reason": "spam" }),
        Source::Messages,
        "Messages deleted by staff",
        "**Channel:** <#60> (`60`)\n**Messages:** 12\n**By:** <@7> (`7`)\n\
         **Reason:** spam",
    );
    for (action, title) in [(74, "Message pinned"), (75, "Message unpinned")] {
        check(
            action,
            &json!({ "options": { "channel_id": "60", "message_id": "80" } }),
            Source::Messages,
            title,
            "**Author:** <@50> (`50`)\n**Channel:** <#60> (`60`)\n\
             **Message:** https://discord.com/channels/1000/60/80\n\
             **By:** <@7> (`7`)",
        );
    }
}

#[test]
fn what_says_nothing_or_belongs_elsewhere_is_not_logged() {
    let moved = json!({ "changes": [{ "key": "position", "old_value": 1, "new_value": 2 }] });
    assert_eq!(logged(11, &moved), None);

    // Stages, events, threads, AutoMod at work, statuses, unknown.
    for action in [83, 100, 110, 112, 143, 144, 145, 146, 150, 192, 999] {
        assert_eq!(logged(action, &json!({})), None, "{action}");
    }
}

#[test]
fn an_action_without_details_is_still_logged() {
    for (action, title) in
        [(16, "Channels reordered"), (191, "Server guide changed")]
    {
        check(action, &json!({}), Source::Server, title, "**By:** <@7> (`7`)");
    }
}

#[test]
fn a_timeout_of_seconds_is_not_a_lifted_one() {
    let until = "2026-01-01T00:00:10+00:00";
    let changes =
        json!([{ "key": "communication_disabled_until", "new_value": until }]);
    let (_, title, text) = logged(24, &json!({ "changes": changes })).unwrap();
    assert_eq!(title, "Member timed out");
    assert!(text.contains("**Lasts:** 10 seconds"), "{text}");
}

#[test]
fn many_roles_still_fit_in_one_embed() {
    let role = json!({ "id": "1234567890123456789", "name": "n".repeat(100) });
    let changes = json!([{ "key": "$add", "new_value": vec![role; 250] }]);
    let (_, _, text) = logged(25, &json!({ "changes": changes })).unwrap();
    assert_eq!(text.chars().count(), limits::embed::DESCRIPTION);
    assert!(text.starts_with("**Member:** <@50> (`50`)\n**By:** <@7> (`7`)"));
}

#[test]
fn another_custom_emoji_for_a_sound_is_logged() {
    let emoji = json!([{ "key": "emoji_id", "old_value": "1", "new_value": "2" }]);
    check(
        131,
        &json!({ "changes": emoji }),
        Source::Server,
        "Sound changed",
        "**Sound:** `50`\n**By:** <@7> (`7`)\n\n**Custom emoji:** changed",
    );
}

#[test]
fn an_app_as_the_target_means_all_of_its_commands() {
    let app = json!({ "target_id": "300", "options": { "application_id": "300" } });
    check(
        121,
        &app,
        Source::Server,
        "Command permissions changed",
        "**App:** <@300> (`300`)\n**Command:** all without their own permissions\n**By:** <@7> (`7`)",
    );
}

#[test]
fn typed_text_cannot_be_empty_or_turn_the_line_around() {
    let changes = json!([
        { "key": "topic", "old_value": "a\u{202E}b\u{2066}\u{061C}", "new_value": "" },
    ]);
    let (_, _, text) = logged(11, &json!({ "changes": changes })).unwrap();
    assert!(text.ends_with("\n\n**Topic:** ab → none"), "{text:?}");
}

#[test]
fn long_texts_are_cut() {
    let topic = "é".repeat(4_000);
    let changes = json!([{ "key": "topic", "old_value": topic, "new_value": "x" }]);
    let (_, _, text) = logged(11, &json!({ "changes": changes })).unwrap();
    assert!(text.ends_with(&format!("**Topic:** {}… → x", "é".repeat(200))));
}
