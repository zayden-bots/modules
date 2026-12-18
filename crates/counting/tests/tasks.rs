use counting::tasks::{
    ChannelPayload,
    KINDS,
    SYNC,
    SYNC_DELAY_SECS,
    SYNC_PREFIX,
    TOPIC,
    continuation_key,
    retry_delay,
};
use zayden_app::tasks::debounce::{bucket_key, retry_key};

#[test]
fn kinds_include_sync_and_topic() {
    assert!(KINDS.contains(&SYNC));
    assert!(KINDS.contains(&TOPIC));
}

#[test]
fn bucket_keys_change_per_window() {
    let a = bucket_key(SYNC_PREFIX, 255, 1_000, SYNC_DELAY_SECS);
    let b = bucket_key(SYNC_PREFIX, 255, 1_000 + 119, SYNC_DELAY_SECS);
    let c = bucket_key(SYNC_PREFIX, 255, 1_080, SYNC_DELAY_SECS);
    assert_eq!(a, "counting:sync:00000000000000ff:8");
    assert_eq!(b, "counting:sync:00000000000000ff:9");
    assert_eq!(c, "counting:sync:00000000000000ff:9");
    assert_eq!(bucket_key("p", 1, 50, 0), "p:0000000000000001:32");
}

#[test]
fn retry_and_continuation_keys() {
    assert_eq!(retry_key("counting:sync:01:2", 1), "counting:sync:01:2:r1");
    assert_eq!(continuation_key("counting:sync:01:2", 3), "counting:sync:01:2:c3");
}

#[test]
fn retry_delay_doubles() {
    assert_eq!(retry_delay(0).as_secs(), 60);
    assert_eq!(retry_delay(2).as_secs(), 240);
    assert!(retry_delay(u8::MAX).as_secs() > 0);
}

#[test]
fn payload_attempt_defaults() {
    let payload: ChannelPayload =
        serde_json::from_str(r#"{"guild_id":1,"channel_id":2}"#)
            .expect("valid payload");
    assert_eq!(payload, ChannelPayload { guild_id: 1, channel_id: 2, attempt: 0 });
}
