//! A Discord with threads and members, which keeps what it was asked.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use serenity::all::{Http, HttpBuilder, Token};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const GUILD: i64 = 1;
const FORUM: i64 = 5;
/// The channel for DMs with a user is their id and this.
const DM: i64 = 1_000_000;

#[derive(Clone, Copy)]
pub(crate) struct Written {
    pub(crate) id: i64,
    pub(crate) author: i64,
    pub(crate) text: &'static str,
}

#[derive(Default)]
struct State {
    members: HashSet<i64>,
    threads: HashMap<i64, Vec<Written>>,
    /// Threads the bot may not read.
    closed_off: HashSet<i64>,
    /// The tags of the forum: the id, the name and whether only staff can set it.
    tags: Vec<(i64, &'static str, bool)>,
    /// The tags on every thread.
    applied: Vec<i64>,
    requests: Vec<Request>,
}

#[derive(Debug, Clone)]
pub(crate) struct Request {
    /// Method and path, without the version of the API.
    pub(crate) line: String,
    pub(crate) body: Value,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn user(id: i64) -> Value {
    json!({ "id": id.to_string(), "username": "someone", "avatar": null })
}

pub(crate) fn message(channel: i64, written: Written) -> Value {
    json!({
        "id": written.id.to_string(),
        "channel_id": channel.to_string(),
        "author": user(written.author),
        "content": written.text,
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
    })
}

fn forum(tags: &[(i64, &str, bool)]) -> Value {
    let tags: Vec<_> = tags
        .iter()
        .map(|(id, name, staff_only)| {
            json!({
                "id": id.to_string(),
                "name": name,
                "moderated": staff_only,
                "emoji_id": null,
                "emoji_name": null
            })
        })
        .collect();
    json!({
        "id": FORUM.to_string(),
        "type": 15,
        "guild_id": GUILD.to_string(),
        "name": "market",
        "position": 0,
        "permission_overwrites": [],
        "available_tags": tags
    })
}

fn thread(id: i64, written: &[Written], applied: &[i64]) -> Value {
    let applied: Vec<_> = applied.iter().map(ToString::to_string).collect();
    json!({
        "id": id.to_string(),
        "type": 11,
        "guild_id": GUILD.to_string(),
        "parent_id": FORUM.to_string(),
        "applied_tags": applied,
        "owner_id": "300",
        "name": "post",
        "last_message_id": written.last().map(|message| message.id.to_string()),
        "message_count": written.len(),
        "member_count": 1,
        "total_message_sent": written.len(),
        "rate_limit_per_user": 0,
        "thread_metadata": {
            "archived": false,
            "auto_archive_duration": 10080,
            "archive_timestamp": "2026-12-01T00:00:00Z",
            "locked": false
        }
    })
}

fn number(text: &str) -> i64 {
    text.parse().unwrap_or_default()
}

fn error(status: u16, code: u32) -> (u16, Value) {
    (status, json!({ "code": code, "message": "no" }))
}

/// The oldest hundred after a message, newest first, as Discord does it.
fn page(channel: i64, written: &[Written], query: &str) -> Value {
    let after = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("after="))
        .map_or(0, number);
    let mut page: Vec<_> = written
        .iter()
        .filter(|message| message.id > after)
        .take(100)
        .map(|written| message(channel, *written))
        .collect();
    page.reverse();
    Value::Array(page)
}

fn answer(state: &State, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let parts: Vec<_> = path.split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", ["guilds", _, "members", id]) => {
            if !state.members.contains(&number(id)) {
                return error(404, 10007);
            }
            let member = json!({
                "user": user(number(id)),
                "roles": [],
                "joined_at": "2026-01-01T00:00:00Z",
                "deaf": false,
                "mute": false,
                "flags": 0
            });
            (200, member)
        },
        ("POST", ["users", "@me", "channels"]) => {
            let id =
                body.get("recipient_id").and_then(Value::as_str).map_or(0, number);
            let channel = json!({
                "id": (DM + id).to_string(),
                "type": 1,
                "recipients": [user(id)]
            });
            (200, channel)
        },
        (_, ["channels", id, rest @ ..]) => {
            let id = number(id);
            if id == FORUM {
                return (200, forum(&state.tags));
            }
            let sent = Written { id: 1, author: 300, text: "" };
            if id > DM && id < 2 * DM {
                return (200, message(id, sent));
            }
            let Some(written) = state.threads.get(&id) else {
                return error(404, 10003);
            };
            if state.closed_off.contains(&id) {
                return error(403, 50001);
            }
            match (method, rest) {
                ("GET", ["messages"]) => (200, page(id, written, query)),
                ("POST", ["messages"]) => (200, message(id, sent)),
                ("DELETE", _) => (204, Value::Null),
                _ => (200, thread(id, written, &state.applied)),
            }
        },
        _ => error(404, 0),
    }
}

async fn serve(mut socket: TcpStream, state: Arc<Mutex<State>>) -> Option<()> {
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
            .map_or(0, |(_, length)| number(length.trim()));
        if i64::try_from(body.len()).ok()? >= length {
            break (head.to_owned(), body.to_owned());
        }
    };
    let mut words = head.split_whitespace();
    let method = words.next()?;
    let path = words.next()?.strip_prefix("/api/v10/")?;
    let body = serde_json::from_str(&body).unwrap_or_default();

    let (status, reply) = answer(&lock(&state), method, path, &body);
    let request = Request { line: format!("{method} {path}"), body };
    lock(&state).requests.push(request);
    let reply = if reply.is_null() { String::new() } else { reply.to_string() };
    let response = format!(
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    );
    socket.write_all(response.as_bytes()).await.ok()?;
    socket.shutdown().await.ok()
}

pub(crate) struct Discord {
    state: Arc<Mutex<State>>,
    pub(crate) http: Http,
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

    pub(crate) fn has_member(&self, user: i64) {
        lock(&self.state).members.insert(user);
    }

    /// The messages from the oldest to the newest.
    pub(crate) fn has_thread(&self, id: i64, written: Vec<Written>) {
        lock(&self.state).threads.insert(id, written);
    }

    pub(crate) fn has_tags(
        &self,
        tags: &[(i64, &'static str, bool)],
        applied: &[i64],
    ) {
        let mut state = lock(&self.state);
        state.tags = tags.to_vec();
        state.applied = applied.to_vec();
    }

    pub(crate) fn close_off(&self, thread: i64) {
        lock(&self.state).closed_off.insert(thread);
    }

    pub(crate) fn let_in(&self, thread: i64) {
        lock(&self.state).closed_off.remove(&thread);
    }

    /// What arrived since the last call.
    pub(crate) fn requests(&self) -> Vec<Request> {
        std::mem::take(&mut lock(&self.state).requests)
    }

    /// The users who got a DM since the last call, with the text.
    pub(crate) fn dms(&self) -> Vec<(i64, String)> {
        self.requests()
            .into_iter()
            .filter_map(|request| {
                let channel = request
                    .line
                    .strip_prefix("POST channels/")?
                    .strip_suffix("/messages")?;
                let user = number(channel).checked_sub(DM).filter(|id| *id > 0)?;
                Some((user, request.body.get("content")?.as_str()?.to_owned()))
            })
            .collect()
    }
}
