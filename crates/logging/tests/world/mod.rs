//! A server with a log, and a Discord that keeps what the bot posts.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use logging::poster::{Memory, Poster};
use secrecy::SecretString;
use serde_json::{Value, json};
use serenity::all::{ApplicationId, HttpBuilder, Token, UserId};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use zayden_app::applications::{
    AppKind,
    ApplicationStore,
    Keyring,
    NewApplication,
    Slot,
};
use zayden_app::config::BotConfig;
use zayden_app::guilds::GuildPresence;
use zayden_app::state::AppState;
use zayden_core::Identity;

const KEY: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
pub(crate) const GUILD: i64 = 1;
pub(crate) const ZAYDEN: u64 = 300;
pub(crate) const MARIA: u64 = 301;
pub(crate) const OTHER_BOT: u64 = 400;
const UNKNOWN_CHANNEL: u32 = 10_003;

#[derive(Default)]
pub(crate) struct Discord {
    /// What a channel answers with, if not 200.
    pub(crate) refuses: HashMap<i64, u16>,
    pub(crate) lookups: Vec<String>,
    posts: Vec<(i64, Value)>,
}

type Shared = Arc<Mutex<Discord>>;

fn lock(discord: &Shared) -> MutexGuard<'_, Discord> {
    discord.lock().unwrap_or_else(PoisonError::into_inner)
}

fn answer(discord: &Shared, method: &str, path: &str, body: Value) -> (u16, Value) {
    let user = |id: &str| {
        let bot = id == OTHER_BOT.to_string();
        json!({ "id": id, "username": "someone", "avatar": null, "bot": bot })
    };
    let parts: Vec<_> = path.split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", ["users", id]) => {
            lock(discord).lookups.push((*id).to_owned());
            (200, user(id))
        },
        ("POST", ["channels", id, "messages"]) => {
            let channel = id.parse().unwrap_or_default();
            lock(discord).posts.push((channel, body));
            let refuses = lock(discord).refuses.get(&channel).copied();
            if let Some(status) = refuses {
                let code = if status == 404 { UNKNOWN_CHANNEL } else { 0 };
                return (status, json!({ "code": code, "message": "no" }));
            }
            let message = json!({
                "id": "1",
                "channel_id": id,
                "author": user("300"),
                "content": "",
                "timestamp": "2026-12-01T00:00:00Z",
                "edited_timestamp": null,
                "tts": false,
                "mention_everyone": false,
                "mentions": [],
                "mention_roles": [],
                "attachments": [],
                "embeds": [],
                "pinned": false,
                "type": 0
            });
            (200, message)
        },
        _ => (404, json!({ "code": 0, "message": "no" })),
    }
}

async fn serve(mut socket: TcpStream, discord: Shared) -> Option<()> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head, body) = loop {
        let read = socket.read(&mut chunk).await.ok().filter(|read| *read > 0)?;
        bytes.extend_from_slice(chunk.get(..read)?);
        let text = String::from_utf8_lossy(&bytes);
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let length = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, length)| length.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if body.len() >= length {
            break (head.to_owned(), body.to_owned());
        }
    };
    let mut words = head.split_whitespace();
    let method = words.next()?;
    let path = words.next()?.strip_prefix("/api/v10/")?;
    let body = serde_json::from_str(&body).unwrap_or_default();

    let (status, reply) = answer(&discord, method, path, body);
    let reply = reply.to_string();
    let response = format!(
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    );
    socket.write_all(response.as_bytes()).await.ok()?;
    socket.shutdown().await.ok()
}

fn config() -> BotConfig {
    BotConfig {
        discord_token: SecretString::from("test-bot-token"),
        bungie_api_key: None,
        ai_provider_key: None,
        google_api_key: None,
        discord_client_secret: None,
        spotify: None,
        ai_api_endpoint: String::new(),
        ai_model: String::new(),
        ai_model_structured: String::new(),
        ai_model_pro: String::new(),
        bot_owner: 0,
        zayden_guild: 0,
        llamad2_guild: 0,
        zayden_id: ZAYDEN,
        maria_id: None,
        auto_leave: false,
        error_log_webhook: None,
        normal_log_webhook: None,
        cf_proxy_url: None,
        deadlock_api_key: None,
        youtube_cookies: None,
        palworld_paldex_url: None,
        palworld_palcalc_url: None,
        palworld_save_dir: None,
        palworld_uploads_dir: PathBuf::new(),
        pelican: None,
        jellyfin: None,
        hosting: None,
        redirect_uri: String::new(),
        dashboard_url: String::new(),
        bind_addr: String::new(),
        invite_url: None,
        upgrade_url: None,
        kofi_verification_token: None,
        patreon: None,
        youtube: None,
        discord_sku_pro: None,
        discord_sku_ultra: None,
        radio_stations: Arc::from(Vec::new()),
    }
}

pub(crate) struct World {
    pub(crate) poster: Poster,
    discord: Shared,
}

impl World {
    /// Zayden and Maria are in the server.
    #[expect(
        clippy::expect_used,
        reason = "a free helper sits outside the #[test] items clippy.toml exempts"
    )]
    pub(crate) async fn new(pool: &PgPool) -> Self {
        for (id, slot) in [(ZAYDEN, Slot::Zayden), (MARIA, Slot::Maria)] {
            let id = id.cast_signed();
            let bot = NewApplication {
                application_id: id,
                slot,
                bot_user_id: id,
                name: slot.name(),
                avatar: None,
            };
            ApplicationStore::register_default(pool, &bot)
                .await
                .expect("the bot is stored");
            GuildPresence::joined(pool, GUILD, id, Timestamp::now())
                .await
                .expect("the bot is in the server");
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("the port is known");
        let discord = Shared::default();
        let served = Arc::clone(&discord);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(serve(socket, Arc::clone(&served)));
            }
        });
        let token: Token = "MTAw.test.token".parse().expect("a well-formed token");
        let http = HttpBuilder::new(token)
            .proxy(format!("http://{address}"))
            .ratelimiter_disabled(true)
            .build();

        let mut app = AppState::new(pool.clone(), &config());
        let keyring = Keyring::parse(&format!("1:{KEY}"), "1").expect("a key");
        app.keyring = Some(Arc::new(keyring));
        let poster = Poster {
            http: Arc::new(http),
            app: Arc::new(app),
            memory: Arc::new(Memory::default()),
            me: Identity {
                application_id: ApplicationId::new(ZAYDEN),
                user_id: UserId::new(ZAYDEN),
                slot: Slot::Zayden,
                kind: AppKind::Default,
            },
        };
        Self { poster, discord }
    }

    pub(crate) fn discord(&self) -> MutexGuard<'_, Discord> {
        lock(&self.discord)
    }

    pub(crate) fn last_text(&self) -> Option<String> {
        let (_, message) = self.discord().posts.last()?.clone();
        let entry = message.get("embeds")?.as_array()?.last()?;
        Some(entry.get("description")?.as_str()?.to_owned())
    }

    /// The channel and the titles of each message since the last call.
    pub(crate) fn posted(&self) -> Vec<(i64, Vec<String>)> {
        let posts = std::mem::take(&mut self.discord().posts);
        posts
            .into_iter()
            .map(|(channel, message)| {
                let embeds = message.get("embeds").and_then(Value::as_array);
                let titles = embeds
                    .into_iter()
                    .flatten()
                    .filter_map(|embed| embed.get("title")?.as_str())
                    .map(ToOwned::to_owned)
                    .collect();
                (channel, titles)
            })
            .collect()
    }
}
