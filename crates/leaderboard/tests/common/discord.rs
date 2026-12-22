use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use serenity::all::{Http, HttpBuilder, Token};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Route {
    Send,
    Edit,
    Delete,
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    Send { channel: u64 },
    Edit { channel: u64, message: u64 },
    Delete { channel: u64, message: u64 },
    User(u64),
}

impl Call {
    fn parse(method: &str, path: &str) -> Option<Self> {
        let rest = path.strip_prefix("/api/v10/")?;
        let parts: Vec<&str> = rest.split('/').collect();
        match (method, parts.as_slice()) {
            ("POST", ["channels", channel, "messages"]) => {
                Some(Self::Send { channel: channel.parse().ok()? })
            },
            ("PATCH", ["channels", channel, "messages", message]) => {
                Some(Self::Edit {
                    channel: channel.parse().ok()?,
                    message: message.parse().ok()?,
                })
            },
            ("DELETE", ["channels", channel, "messages", message]) => {
                Some(Self::Delete {
                    channel: channel.parse().ok()?,
                    message: message.parse().ok()?,
                })
            },
            ("GET", ["users", user]) => Some(Self::User(user.parse().ok()?)),
            _ => None,
        }
    }

    const fn route(self) -> Route {
        match self {
            Self::Send { .. } => Route::Send,
            Self::Edit { .. } => Route::Edit,
            Self::Delete { .. } => Route::Delete,
            Self::User(_) => Route::User,
        }
    }
}

/// Tells the test a message arrived, then waits to be allowed to answer it.
pub(crate) type Hold = (oneshot::Sender<()>, oneshot::Receiver<()>);

#[derive(Default)]
pub(crate) struct State {
    failing: HashMap<Route, u16>,
    requests: Vec<(Call, Value)>,
    sent: u64,
    pub hold_send: Option<Hold>,
}

pub(crate) fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The id of the first message the fake creates; later ones count up.
pub(crate) const FIRST_MESSAGE: u64 = 5_000;

fn user_json(id: u64) -> Value {
    json!({
        "id": id.to_string(),
        "username": format!("user{id}"),
        "global_name": format!("Name {id}"),
        "avatar": null
    })
}

fn message_json(channel: u64, message: u64) -> Value {
    json!({
        "id": message.to_string(),
        "channel_id": channel.to_string(),
        "author": user_json(1),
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

fn answer(state: &mut State, call: Call) -> (u16, Option<Value>) {
    if let Some(&status) = state.failing.get(&call.route()) {
        return (status, Some(json!({ "code": 0, "message": "no" })));
    }
    match call {
        Call::Send { channel } => {
            let message = FIRST_MESSAGE + state.sent;
            state.sent += 1;
            (200, Some(message_json(channel, message)))
        },
        Call::Edit { channel, message } => {
            (200, Some(message_json(channel, message)))
        },
        Call::Delete { .. } => (204, None),
        Call::User(user) => (200, Some(user_json(user))),
    }
}

/// The request line and the JSON body, or `null` without one.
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
    let call = Call::parse(request.next()?, request.next()?)?;

    let hold = {
        let mut state = lock(&state);
        state.requests.push((call, body));
        if call.route() == Route::Send { state.hold_send.take() } else { None }
    };
    if let Some((arrived, proceed)) = hold {
        arrived.send(()).ok()?;
        proceed.await.ok()?;
    }

    let (status, body) = answer(&mut lock(&state), call);
    let body = body.map_or_else(String::new, |body| body.to_string());
    let response = format!(
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.ok()?;
    socket.shutdown().await.ok()
}

pub(crate) struct Discord {
    pub state: Arc<Mutex<State>>,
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

    pub(crate) fn fail(&self, route: Route, status: u16) {
        lock(&self.state).failing.insert(route, status);
    }

    pub(crate) fn heal(&self) {
        lock(&self.state).failing.clear();
    }

    /// The requests and their bodies since the last call.
    pub(crate) fn requests(&self) -> Vec<(Call, Value)> {
        std::mem::take(&mut lock(&self.state).requests)
    }
}
