//! Shared helpers for integration tests: a scripted local HTTP server and
//! temporary provider homes. No test reaches the real network or home directory.

#![allow(dead_code)]

use noquota::{Client, Provider};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

/// A local server that answers every request with the same canned response.
pub struct MockServer {
    pub url: Url,
    hits: Arc<AtomicUsize>,
}

impl MockServer {
    /// Number of requests the server has received so far.
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

/// Start a server on 127.0.0.1 that replies with `status`, `extra_headers`
/// (each ending in `\r\n`) and `body`.
pub async fn serve(status: u16, extra_headers: &'static str, body: &'static str) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local port");
    let addr = listener.local_addr().expect("local addr");
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            counter.fetch_add(1, Ordering::SeqCst);
            let mut buffer = [0u8; 8192];
            let _ = socket.read(&mut buffer).await;
            let response = format!(
                "HTTP/1.1 {status} STATUS\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    let url = Url::parse(&format!("http://{addr}/usage")).expect("valid local url");
    MockServer { url, hits }
}

/// A client whose Claude, Codex and Antigravity homes are `home`, pointed at
/// `endpoint` for the given provider.
pub fn client_for(provider: Provider, home: &Path, endpoint: Url) -> Client {
    Client::builder()
        .home(provider, home)
        .endpoint(provider, endpoint)
        .build()
        .expect("build client")
}

/// Write a file under `home`, creating parent directories.
pub fn write_file(home: &Path, name: &str, body: &str) {
    let path = home.join(name);
    std::fs::create_dir_all(path.parent().expect("parent dir")).expect("create dirs");
    std::fs::write(path, body).expect("write fixture");
}

/// Far-future expiry in epoch milliseconds, so fixtures are never stale.
pub const FAR_FUTURE_MS: i64 = 4_102_444_800_000;
