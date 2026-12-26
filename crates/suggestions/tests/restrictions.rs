use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use serenity::all::{Http, HttpBuilder, Message, Reaction, Token};
use sqlx::PgPool;
use suggestions::Suggestions;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use zayden_app::config::SettingsStore;
use zayden_app::config::tables::SuggestionsSettingsRow;
use zayden_app::restrictions::{Action, NewRestriction, restrict};

const GUILD: i64 = 10;
const CHANNEL: i64 = 20;
const REVIEW: i64 = 21;
const MESSAGE: u64 = 30;
const RESTRICTED: i64 = 100;
const MEMBER: i64 = 101;

fn message(author: i64) -> Value {
    json!({
        "id": MESSAGE.to_string(),
        "channel_id": CHANNEL.to_string(),
        "guild_id": GUILD.to_string(),
        "author": { "id": author.to_string(), "username": "member", "avatar": null },
        "content": "More pies",
        "timestamp": "2026-01-01T00:00:00Z",
        "edited_timestamp": null,
        "tts": false,
        "mention_everyone": false,
        "mentions": [],
        "mention_roles": [],
        "attachments": [],
        "embeds": [],
        "pinned": false,
        "type": 0,
        "reactions": [{
            "count": 50,
            "count_details": { "burst": 0, "normal": 50 },
            "me": false,
            "me_burst": false,
            "emoji": { "id": null, "name": "👍" },
            "burst_colors": []
        }]
    })
}

type Writes = Arc<Mutex<Vec<String>>>;

/// Answers reads with one message by `author` and refuses every write.
async fn serve(mut socket: TcpStream, author: i64, writes: Writes) -> Option<()> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 4096];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = socket.read(&mut chunk).await.ok().filter(|read| *read > 0)?;
        head.extend_from_slice(chunk.get(..read)?);
    }
    let head = String::from_utf8_lossy(&head);
    let mut line = head.split_whitespace();
    let (method, path) = (line.next()?, line.next()?);
    let (status, body) = if method != "GET" {
        let path = path.strip_prefix("/api/v10/")?;
        writes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{method} {path}"));
        (403, json!({ "code": 0, "message": "no" }))
    } else if path.ends_with(&format!("/messages/{MESSAGE}")) {
        (200, message(author))
    } else {
        (200, json!([]))
    };
    let body = body.to_string();
    let response = format!(
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.ok()?;
    socket.shutdown().await.ok()
}

#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
async fn discord(author: i64) -> (Http, Writes) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("the port is known");
    let writes = Writes::default();
    let served = Arc::clone(&writes);
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(serve(socket, author, Arc::clone(&served)));
        }
    });
    let token: Token = "MTAw.test.token".parse().expect("a well-formed token");
    let http = HttpBuilder::new(token)
        .proxy(format!("http://{address}"))
        .ratelimiter_disabled(true)
        .build();
    (http, writes)
}

async fn settings(
    pool: &PgPool,
) -> sqlx::Result<SettingsStore<SuggestionsSettingsRow>> {
    let mut conn = pool.acquire().await?;
    restrict(&mut conn, &NewRestriction {
        guild: GUILD,
        user: RESTRICTED,
        action: Action::Suggestion,
        by: 9,
        reason: None,
        until: None,
    })
    .await?;
    sqlx::query!(
        "INSERT INTO suggestions_settings
             (guild_id, suggestions_channel_id, review_channel_id)
         VALUES ($1, $2, $3)",
        GUILD,
        CHANNEL,
        REVIEW
    )
    .execute(&mut *conn)
    .await?;
    Ok(SettingsStore::new(pool.clone(), broadcast::channel(1).0))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restricted_member_opens_no_suggestion(pool: PgPool) {
    let settings = settings(&pool).await.unwrap();

    for (author, expected) in [
        (RESTRICTED, vec![]),
        (MEMBER, vec![format!(
            "POST channels/{CHANNEL}/messages/{MESSAGE}/threads"
        )]),
    ] {
        let (http, writes) = discord(author).await;
        let message: Message = serde_json::from_value(message(author)).unwrap();
        let result = Suggestions::message(&http, &pool, &message, &settings).await;

        assert_eq!(result.is_ok(), expected.is_empty(), "{result:?}");
        assert_eq!(*writes.lock().unwrap(), expected);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn votes_do_not_send_a_restricted_member_to_review(pool: PgPool) {
    let settings = settings(&pool).await.unwrap();
    let reaction: Reaction = serde_json::from_value(json!({
        "user_id": "5",
        "channel_id": CHANNEL.to_string(),
        "message_id": MESSAGE.to_string(),
        "guild_id": GUILD.to_string(),
        "emoji": { "id": null, "name": "👍" },
        "burst": false,
        "type": 0
    }))
    .unwrap();

    for (author, expected) in [
        (RESTRICTED, vec![]),
        (MEMBER, vec![format!("POST channels/{REVIEW}/messages")]),
    ] {
        let (http, writes) = discord(author).await;
        let result = Suggestions::reaction(&http, &pool, &reaction, &settings).await;

        assert_eq!(result.is_ok(), expected.is_empty(), "{result:?}");
        assert_eq!(*writes.lock().unwrap(), expected);
    }
}
