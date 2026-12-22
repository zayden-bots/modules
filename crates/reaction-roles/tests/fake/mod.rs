//! A Discord that answers the role calls, after
//! `platform/zayden-core/tests/roles.rs`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use serenity::all::{ApplicationId, Http, HttpBuilder, Permissions, Token, UserId};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use zayden_app::applications::{AppKind, ApplicationStore, NewApplication, Slot};
use zayden_app::parents::ensure_guild;
use zayden_core::{Identity, as_i64};

const APP: u64 = 1001;
const BOT: u64 = 9_000;
const BOT_ROLE: u64 = 900;
pub(crate) const LOW: u64 = 501;
pub(crate) const ABOVE_BOT: u64 = 505;

pub(crate) const ME: Identity = Identity {
    application_id: ApplicationId::new(APP),
    user_id: UserId::new(BOT),
    slot: Slot::Zayden,
    kind: AppKind::Default,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    Add(u64, u64),
    Remove(u64, u64),
}

#[derive(Default)]
struct State {
    members: HashMap<u64, Vec<u64>>,
    changes: Vec<Change>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn role_json(id: u64, position: i16, permissions: Permissions) -> Value {
    json!({
        "id": id.to_string(),
        "name": "role",
        "color": 0,
        "colors": {
            "primary_color": 0,
            "secondary_color": null,
            "tertiary_color": null
        },
        "hoist": false,
        "managed": false,
        "mentionable": false,
        "permissions": permissions.bits().to_string(),
        "position": position,
        "icon": null,
        "unicode_emoji": null
    })
}

fn member_json(user: u64, roles: &[u64]) -> Value {
    json!({
        "user": { "id": user.to_string(), "username": "member", "avatar": null },
        "roles": roles.iter().map(u64::to_string).collect::<Vec<_>>(),
        "joined_at": "2025-01-01T00:00:00Z",
        "deaf": false,
        "mute": false,
        "flags": 0
    })
}

fn answer(state: &mut State, method: &str, path: &[&str]) -> (u16, Option<Value>) {
    let missing = (404, Some(json!({ "code": 0, "message": "no" })));
    let id = |part: &str| part.parse::<u64>().unwrap_or_default();
    match (method, path) {
        ("GET", [guild, "roles"]) => (
            200,
            Some(json!([
                role_json(id(guild), 0, Permissions::empty()),
                role_json(BOT_ROLE, 10, Permissions::MANAGE_ROLES),
                role_json(LOW, 1, Permissions::empty()),
                role_json(ABOVE_BOT, 20, Permissions::empty()),
            ])),
        ),
        ("GET", [_, "members", user]) => state
            .members
            .get(&id(user))
            .map_or(missing, |roles| (200, Some(member_json(id(user), roles)))),
        ("PUT", [_, "members", user, "roles", role]) => {
            let (user, role) = (id(user), id(role));
            state.changes.push(Change::Add(user, role));
            state.members.entry(user).or_default().push(role);
            (204, None)
        },
        ("DELETE", [_, "members", user, "roles", role]) => {
            let (user, role) = (id(user), id(role));
            state.changes.push(Change::Remove(user, role));
            state.members.entry(user).or_default().retain(|held| *held != role);
            (204, None)
        },
        _ => missing,
    }
}

async fn serve(mut socket: TcpStream, state: Arc<Mutex<State>>) -> Option<()> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = socket.read(&mut chunk).await.ok().filter(|read| *read > 0)?;
        head.extend_from_slice(chunk.get(..read)?);
    }
    let head = String::from_utf8(head).ok()?;
    let mut request = head.split_whitespace();
    let method = request.next()?;
    let path: Vec<&str> =
        request.next()?.strip_prefix("/api/v10/guilds/")?.split('/').collect();

    let (status, body) = answer(&mut lock(&state), method, &path);
    let body = body.map_or_else(String::new, |body| body.to_string());
    let response = format!(
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.ok()?;
    socket.shutdown().await.ok()
}

pub(crate) struct Discord {
    state: Arc<Mutex<State>>,
    pub(crate) http: Http,
}

impl Discord {
    pub(crate) fn member(&self, user: u64, roles: &[u64]) {
        lock(&self.state).members.insert(user, roles.to_vec());
    }

    /// The role changes asked for since the last call.
    pub(crate) fn changes(&self) -> Vec<Change> {
        std::mem::take(&mut lock(&self.state).changes)
    }
}

/// Guild role lookups are cached per process: give every test its own guild.
#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
pub(crate) async fn setup(pool: &PgPool, guild: u64) -> Discord {
    ensure_guild(pool, as_i64(guild)).await.expect("the guild is stored");
    let app = NewApplication {
        application_id: as_i64(APP),
        slot: Slot::Zayden,
        bot_user_id: as_i64(BOT),
        name: Slot::Zayden.name(),
        avatar: None,
    };
    ApplicationStore::register_default(pool, &app)
        .await
        .expect("the application registers");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("the port is known");
    let state = Arc::new(Mutex::new(State::default()));
    lock(&state).members.insert(BOT, vec![BOT_ROLE]);

    let served = Arc::clone(&state);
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
    Discord { state, http }
}
