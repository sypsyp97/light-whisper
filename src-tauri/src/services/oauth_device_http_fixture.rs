use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};

/// Loopback HTTP fixture. Record a request only after its complete body arrives.
pub(super) struct Fixture {
    pub(super) endpoint: String,
    times: Arc<Mutex<Vec<Instant>>>,
    server: JoinHandle<()>,
}

impl Fixture {
    pub(super) async fn new(replies: Vec<(u16, Value)>) -> Self {
        Self::new_with_body_delay(replies, std::time::Duration::ZERO).await
    }

    pub(super) async fn new_with_body_delay(
        replies: Vec<(u16, Value)>,
        body_delay: std::time::Duration,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/device", listener.local_addr().unwrap());
        let times = Arc::new(Mutex::new(Vec::new()));
        let received = Arc::clone(&times);
        let server = tokio::spawn(async move {
            let mut replies = VecDeque::from(replies);
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = BufReader::new(socket);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if socket.read_line(&mut line).await.unwrap() == 0 {
                        return;
                    }
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("Content-Length") {
                            length = value.trim().parse().unwrap();
                        }
                    }
                }
                socket.read_exact(&mut vec![0; length]).await.unwrap();
                received.lock().unwrap().push(Instant::now());
                let (status, body) = replies.pop_front().unwrap_or((500, Value::Null));
                let body = body.to_string();
                let reply = format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                socket.write_all(reply.as_bytes()).await.unwrap();
                if !body_delay.is_zero() {
                    tokio::time::sleep(body_delay).await;
                }
                let _ = socket.write_all(body.as_bytes()).await;
            }
        });
        Self {
            endpoint,
            times,
            server,
        }
    }

    pub(super) fn times(&self) -> Vec<Instant> {
        self.times.lock().unwrap().clone()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

pub(super) fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}
