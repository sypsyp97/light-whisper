use super::local_itn_model::{download_verified, verify_model};
use std::{fs, path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::oneshot,
    task::JoinHandle,
};

const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("itn-test-{:016x}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn files(&self) -> Vec<PathBuf> {
        fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }

    fn model(&self) -> PathBuf {
        self.0.join("model.gguf")
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn server(
    first: impl AsRef<[u8]>,
    last: &'static [u8],
) -> (String, oneshot::Sender<()>, JoinHandle<()>) {
    server_until(first, last, None).await
}

async fn server_until(
    first: impl AsRef<[u8]>,
    last: &'static [u8],
    hold_open: Option<oneshot::Receiver<()>>,
) -> (String, oneshot::Sender<()>, JoinHandle<()>) {
    let first = first.as_ref().to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/model", listener.local_addr().unwrap());
    let (release, wait) = oneshot::channel();
    let serve = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        reader.get_mut().write_all(&first).await.unwrap();
        if wait.await.is_ok() {
            let _ = reader.get_mut().write_all(last).await;
            if let Some(hold) = hold_open {
                let _ = hold.await;
            }
        }
    });
    (url, release, serve)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

#[tokio::test]
async fn verifies_cache_size_and_digest() {
    let dir = Directory::new();
    let path = dir.model();
    assert!(verify_model(&path, 3, ABC).await.is_err());
    fs::write(&path, b"abc").unwrap();
    verify_model(&path, 3, ABC).await.unwrap();
    assert!(verify_model(&path, 4, ABC).await.is_err());
    assert!(verify_model(&path, 3, "invalid").await.is_err());
    fs::write(&path, b"abd").unwrap();
    assert!(verify_model(&path, 3, ABC).await.is_err());
}

#[tokio::test]
async fn rejects_failed_transfers_and_retries_without_losing_existing_file() {
    let dir = Directory::new();
    let path = dir.model();
    fs::write(&path, b"old").unwrap();
    let client = client();
    for (response, size) in [
        (
            &b"HTTP/1.1 404 Not Found\r\nContent-Length: 3\r\n\r\nabc"[..],
            3,
        ),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabd", 3),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\na", 3),
        (b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nab", 3),
        (b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nabcd", 3),
        (b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nabc", 4),
    ] {
        let (url, release, _serve) = server(response, b"").await;
        release.send(()).unwrap();
        assert!(download_verified(&client, &url, &path, size, ABC)
            .await
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(dir.files(), vec![path.clone()]);
    }
    let (url, release, _serve) =
        server(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc", b"").await;
    release.send(()).unwrap();
    download_verified(&client, &url, &path, 3, ABC)
        .await
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abc");
    assert_eq!(dir.files(), vec![path]);
}

async fn paused_download(
    dir: &Directory,
    marker: u8,
) -> (
    JoinHandle<std::io::Result<()>>,
    oneshot::Sender<()>,
    PathBuf,
) {
    use sha2::{Digest, Sha256};
    let prefix = vec![marker; 64 * 1024];
    let size = prefix.len() + 1;
    let digest = format!(
        "{:x}",
        Sha256::new()
            .chain_update(&prefix)
            .chain_update(b"!")
            .finalize()
    );
    let mut response = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").into_bytes();
    response.extend_from_slice(&prefix);
    let (url, release, _serve) = server(response, b"!").await;
    let path = dir.model();
    let task = tokio::spawn(async move {
        download_verified(&client(), &url, &path, size as u64, &digest).await
    });
    let stage = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            assert!(
                !task.is_finished(),
                "transfer returned before the server released its final byte"
            );
            assert_eq!(fs::read(dir.model()).unwrap(), b"old");
            for file in dir.files() {
                if file != dir.model() {
                    if let Ok(bytes) = fs::read(&file) {
                        if !bytes.is_empty() && prefix.starts_with(&bytes) {
                            return file;
                        }
                    }
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("transfer must write its prefix to a staging file while the server pauses");
    (task, release, stage)
}

#[tokio::test]
async fn paused_transfers_stage_separately_and_aborting_one_preserves_the_other() {
    let dir = Directory::new();
    let path = dir.model();
    fs::write(&path, b"old").unwrap();
    let (first, release_first, first_stage) = paused_download(&dir, b'a').await;
    let (second, release_second, second_stage) = paused_download(&dir, b'b').await;
    assert_ne!(first_stage, second_stage);
    assert_eq!(fs::read(&path).unwrap(), b"old");
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    drop(release_first);
    assert!(!first_stage.exists());
    assert!(second_stage.is_file());
    assert_eq!(dir.files().len(), 2);
    assert_eq!(fs::read(&path).unwrap(), b"old");
    release_second.send(()).unwrap();
    second.await.unwrap().unwrap();
    let mut expected = vec![b'b'; 64 * 1024];
    expected.push(b'!');
    assert_eq!(fs::read(&path).unwrap(), expected);
    assert_eq!(dir.files(), vec![path]);
}

#[tokio::test]
async fn oversized_later_chunk_fails_before_eof_without_staging_excess_bytes() {
    let dir = Directory::new();
    let path = dir.model();
    fs::write(&path, b"old").unwrap();
    let (close, hold) = oneshot::channel();
    let (url, send_excess, serve) = server_until(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n",
        b"3\r\nbcd\r\n",
        Some(hold),
    )
    .await;
    let dest = path.clone();
    let task = tokio::spawn(async move { download_verified(&client(), &url, &dest, 3, ABC).await });
    let stage = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            assert!(!task.is_finished());
            for file in dir.files() {
                if file != path && fs::read(&file).is_ok_and(|bytes| bytes == b"a") {
                    return file;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("first chunk must reach staging before sending the second");
    send_excess.send(()).unwrap();
    let bounded = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if fs::metadata(&stage).is_ok_and(|entry| entry.len() > 3) {
                return false;
            }
            if task.is_finished() {
                return true;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or(false);
    if !bounded {
        task.abort();
    }
    let result = task.await;
    drop(close);
    serve.await.unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(dir.files(), vec![path]);
    assert!(
        bounded,
        "excess chunk must fail before EOF without exceeding the staging bound"
    );
    assert!(result.unwrap().is_err());
}
