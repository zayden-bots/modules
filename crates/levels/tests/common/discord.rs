//! A Discord that knows when members joined, and can go down.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use serde_json::json;
use serenity::all::{Http, HttpBuilder, Token, UserId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Default)]
struct State {
    joined: HashMap<u64, Timestamp>,
    calls: usize,
    down: bool,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn answer(state: &mut State, path: &str) -> (u16, String) {
    state.calls += 1;
    if state.down {
        return (500, json!({ "code": 0, "message": "down" }).to_string());
    }
    let user = path
        .split_once("/members/")
        .and_then(|(_, user)| user.parse::<u64>().ok())
        .and_then(|user| Some((user, state.joined.get(&user)?)));
    let Some((user, joined)) = user else {
        return (404, json!({ "code": 0, "message": "no" }).to_string());
    };
    let member = json!({
        "user": { "id": user.to_string(), "username": "member", "avatar": null },
        "roles": [],
        "joined_at": joined.to_string(),
        "deaf": false,
        "mute": false,
        "flags": 0
    });
    (200, member.to_string())
}

async fn serve(mut socket: TcpStream, state: Arc<Mutex<State>>) -> Option<()> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = socket.read(&mut chunk).await.ok().filter(|read| *read > 0)?;
        head.extend_from_slice(chunk.get(..read)?);
    }
    let head = String::from_utf8(head).ok()?;
    let path = head.split_whitespace().nth(1)?;

    let (status, body) = answer(&mut lock(&state), path);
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

    pub(crate) fn joined(&self, user: UserId, at: Timestamp) {
        lock(&self.state).joined.insert(user.get(), at);
    }

    /// Every request fails while it is down.
    pub(crate) fn set_down(&self, down: bool) {
        lock(&self.state).down = down;
    }

    /// How many requests arrived.
    pub(crate) fn calls(&self) -> usize {
        lock(&self.state).calls
    }
}
