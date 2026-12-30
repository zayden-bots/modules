use honeypot::message_create::unban;
use serenity::all::{GuildId, Http, HttpBuilder, Token, UserId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A Discord that gives these answers, one for each request.
#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
async fn discord(answers: &'static [(u16, &'static str)]) -> Http {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("the port is known");
    tokio::spawn(async move {
        for (status, body) in answers {
            let (mut socket, _) = listener.accept().await.expect("a request");
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.expect("the whole request"));
            }
            let length = body.len();
            let response = format!(
                "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
            );
            socket.write_all(response.as_bytes()).await.expect("an answer");
            socket.shutdown().await.expect("the end of the answer");
        }
    });

    let token: Token = "MTAw.test.token".parse().expect("a well-formed token");
    HttpBuilder::new(token)
        .proxy(format!("http://{address}"))
        .ratelimiter_disabled(true)
        .build()
}

const LOST: (u16, &str) = (502, r#"{"code":0,"message":"bad gateway"}"#);

#[tokio::test]
async fn a_ban_that_an_earlier_try_lifted_counts_as_lifted() {
    let gone = (404, r#"{"code":10026,"message":"Unknown Ban"}"#);
    let http = discord(Box::leak(Box::new([LOST, gone]))).await;

    let result = unban(&http, GuildId::new(1), UserId::new(2)).await;

    assert!(result.is_ok(), "{result:?}");
}

#[tokio::test]
async fn a_refused_unban_is_an_error() {
    let refused = (403, r#"{"code":50013,"message":"Missing Permissions"}"#);
    let http = discord(Box::leak(Box::new([LOST, refused]))).await;

    let result = unban(&http, GuildId::new(1), UserId::new(2)).await;

    assert!(result.is_err());
}
