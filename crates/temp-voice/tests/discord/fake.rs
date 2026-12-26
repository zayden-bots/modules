use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use serenity::all::{Http, HttpBuilder, Permissions, Token};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub(crate) const CATEGORY: u64 = 50;

pub(crate) const DM_CHANNEL: u64 = 70;

/// The id of the first channel the fake creates; later ones count up.
pub(crate) const FIRST_CHANNEL: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    Look(u64),
    Create,
    Move { user: u64, channel: u64 },
    Disconnect(u64),
    Roles,
    Channels,
    Delete(u64),
    Post(u64),
    Permit { channel: u64, user: u64 },
    Revoke { channel: u64, user: u64 },
    OpenDm,
}

impl Call {
    fn parse(method: &str, path: &str, body: &Value) -> Option<Self> {
        let rest = path.strip_prefix("/api/v10/")?;
        let parts: Vec<&str> = rest.split('/').collect();
        match (method, parts.as_slice()) {
            ("GET", ["channels", channel]) => {
                Some(Self::Look(channel.parse().ok()?))
            },
            ("DELETE", ["channels", channel]) => {
                Some(Self::Delete(channel.parse().ok()?))
            },
            ("POST", ["channels", channel, "messages"]) => {
                Some(Self::Post(channel.parse().ok()?))
            },
            ("PUT", ["channels", channel, "permissions", user]) => {
                Some(Self::Permit {
                    channel: channel.parse().ok()?,
                    user: user.parse().ok()?,
                })
            },
            ("DELETE", ["channels", channel, "permissions", user]) => {
                Some(Self::Revoke {
                    channel: channel.parse().ok()?,
                    user: user.parse().ok()?,
                })
            },
            ("POST", ["users", "@me", "channels"]) => Some(Self::OpenDm),
            ("POST", ["guilds", _, "channels"]) => Some(Self::Create),
            ("GET", ["guilds", _, "roles"]) => Some(Self::Roles),
            ("GET", ["guilds", _, "channels"]) => Some(Self::Channels),
            ("PATCH", ["guilds", _, "members", user]) => {
                let user = user.parse().ok()?;
                let channel = body.get("channel_id")?;
                if channel.is_null() {
                    return Some(Self::Disconnect(user));
                }
                Some(Self::Move { user, channel: channel.as_str()?.parse().ok()? })
            },
            _ => None,
        }
    }
}

type Watcher = Box<dyn FnMut(Call) + Send>;

#[derive(Default)]
struct State {
    failing: HashMap<&'static str, (u16, u32)>,
    calls: Vec<Call>,
    created: u64,
    roles: Vec<Value>,
    channels: Vec<u64>,
    watcher: Option<Watcher>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn channel_json(id: u64) -> Value {
    json!({
        "id": id.to_string(),
        "type": 2,
        "guild_id": "1",
        "name": "voice",
        "parent_id": CATEGORY.to_string(),
        "permission_overwrites": [],
        "position": 0
    })
}

pub(crate) fn member_json(user: u64) -> Value {
    json!({
        "user": {
            "id": user.to_string(),
            "username": format!("user{user}"),
            "global_name": null,
            "avatar": null
        },
        "nick": null,
        "roles": [],
        "joined_at": "2026-01-01T00:00:00Z",
        "deaf": false,
        "mute": false,
        "flags": 0
    })
}

fn role_json(id: u64, permissions: Permissions) -> Value {
    json!({
        "id": id.to_string(),
        "name": format!("role{id}"),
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
        "position": 1,
        "icon": null,
        "unicode_emoji": null,
        "flags": 0
    })
}

fn message_json(channel: u64) -> Value {
    json!({
        "id": "9000",
        "channel_id": channel.to_string(),
        "author": { "id": "1", "username": "bot", "avatar": null },
        "content": "",
        "timestamp": "2026-01-01T00:00:00Z",
        "edited_timestamp": null,
        "tts": false,
        "mention_everyone": false,
        "mentions": [],
        "mention_roles": [],
        "attachments": [],
        "embeds": [],
        "pinned": false,
        "type": 0
    })
}

impl State {
    fn handle(&mut self, call: Call) -> (u16, Value) {
        self.calls.push(call);
        if let Some(watcher) = self.watcher.as_mut() {
            watcher(call);
        }
        self.answer(call)
    }

    fn answer(&mut self, call: Call) -> (u16, Value) {
        let name = match call {
            Call::Look(_) => "look",
            Call::Create => "create",
            Call::Move { .. } => "move",
            Call::Disconnect(_) => "disconnect",
            Call::Roles => "roles",
            Call::Channels => "channels",
            Call::Delete(_) => "delete",
            Call::Post(_) => "post",
            Call::Permit { .. } => "permit",
            Call::Revoke { .. } => "revoke",
            Call::OpenDm => "dm",
        };
        if let Some((status, code)) = self.failing.get(name) {
            return (*status, json!({ "code": code, "message": "no" }));
        }
        let body = match call {
            Call::Look(channel) | Call::Delete(channel) => channel_json(channel),
            Call::Create => {
                let channel = FIRST_CHANNEL + self.created;
                self.created += 1;
                channel_json(channel)
            },
            Call::Move { user, .. } | Call::Disconnect(user) => member_json(user),
            Call::Roles => json!(self.roles),
            Call::Channels => {
                self.channels.iter().copied().map(channel_json).collect()
            },
            Call::Post(channel) => message_json(channel),
            Call::Permit { .. } | Call::Revoke { .. } => {
                return (204, Value::Null);
            },
            Call::OpenDm => json!({
                "id": DM_CHANNEL.to_string(),
                "type": 1,
                "recipients": [{ "id": "10", "username": "user10", "avatar": null }]
            }),
        };
        (200, body)
    }
}

async fn read_request(socket: &mut TcpStream) -> Option<(String, Value)> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = socket.read(&mut chunk).await.ok().filter(|read| *read > 0)?;
        data.extend_from_slice(chunk.get(..read)?);
        let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n")
        else {
            continue;
        };
        let head = std::str::from_utf8(data.get(..end)?).ok()?;
        let length = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        let body = data.get(end + 4..)?;
        if body.len() >= length {
            let line = head.lines().next()?.to_owned();
            let body = serde_json::from_slice(body).unwrap_or(Value::Null);
            return Some((line, body));
        }
    }
}

async fn serve(mut socket: TcpStream, state: Arc<Mutex<State>>) -> Option<()> {
    let (line, body) = read_request(&mut socket).await?;
    let mut request = line.split_whitespace();
    let call = Call::parse(request.next()?, request.next()?, &body)?;

    let (status, body) = lock(&state).handle(call);
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let response = format!(
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.ok()?;
    socket.shutdown().await.ok()
}

pub(crate) struct Discord {
    state: Arc<Mutex<State>>,
    pub http: Http,
}

impl Discord {
    #[expect(
        clippy::expect_used,
        reason = "a free helper sits outside the #[test] items clippy.toml exempts"
    )]
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("the port is known");
        let state = Arc::new(Mutex::new(State::default()));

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
        Self { state, http }
    }

    /// Runs for every request, before it is answered.
    pub(crate) fn watch(&self, watcher: impl FnMut(Call) + Send + 'static) {
        lock(&self.state).watcher = Some(Box::new(watcher));
    }

    pub(crate) fn fail(&self, route: &'static str, status: u16, code: u32) {
        lock(&self.state).failing.insert(route, (status, code));
    }

    /// A channel the server lists.
    pub(crate) fn add_channel(&self, id: u64) {
        lock(&self.state).channels.push(id);
    }

    pub(crate) fn add_role(&self, id: u64, permissions: Permissions) {
        lock(&self.state).roles.push(role_json(id, permissions));
    }

    pub(crate) fn calls(&self) -> Vec<Call> {
        lock(&self.state).calls.clone()
    }

    pub(crate) fn deleted(&self) -> Vec<u64> {
        self.calls()
            .into_iter()
            .filter_map(|call| {
                if let Call::Delete(channel) = call { Some(channel) } else { None }
            })
            .collect()
    }
}
