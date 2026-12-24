//! One local server standing in for both Discord and Playback Reporting.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
pub(crate) struct Request {
    pub(crate) path: String,
    pub(crate) body: String,
}

pub(crate) struct Fake {
    pub(crate) url: String,
    log: Arc<Mutex<Vec<Request>>>,
}

impl Fake {
    /// `answer` gives the status and JSON body for a request.
    pub(crate) async fn start(
        answer: impl Fn(&Request) -> (u16, String) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&log);

        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                drop(serve(stream, &answer, &seen).await);
            }
        });

        Ok(Self { url, log })
    }

    pub(crate) fn requests(&self) -> Vec<Request> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

async fn serve(
    mut stream: TcpStream,
    answer: &(impl Fn(&Request) -> (u16, String) + Send + Sync),
    log: &Mutex<Vec<Request>>,
) -> io::Result<()> {
    let mut received = Vec::new();
    let mut chunk = [0; 4096];

    let request = loop {
        if let Some(request) = parse(&received) {
            break request;
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        received.extend(chunk.iter().take(read));
    };

    log.lock().unwrap_or_else(PoisonError::into_inner).push(request.clone());
    let (status, body) = answer(&request);
    let response = format!(
        "HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );

    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

/// `None` until the whole request has arrived.
fn parse(received: &[u8]) -> Option<Request> {
    let text = String::from_utf8_lossy(received);
    let (head, body) = text.split_once("\r\n\r\n")?;

    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    if body.len() < length {
        return None;
    }

    let path = head.split_whitespace().nth(1)?.to_owned();
    Some(Request { path, body: body.to_owned() })
}
