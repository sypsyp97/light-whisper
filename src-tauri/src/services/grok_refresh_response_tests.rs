use super::refresh_tokens_at;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn grok_refresh_response_only_terminal_grant_errors_clear_session() {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut mismatches = Vec::new();
    for (status, body, expected) in [
        (400, r#"{"error":"invalid_grant"}"#, true),
        (401, r#"{"error":"invalid_refresh_token"}"#, true),
        (400, "", false),
        (401, "invalid_grant", false),
        (401, r#"{"error":"invalid_grant""#, false),
        (
            400,
            r#"{"error":"invalid_client","error_description":"invalid_grant"}"#,
            false,
        ),
        (401, r#"{"error":{"message":"invalid_grant"}}"#, false),
        (403, r#"{"error":"invalid_grant"}"#, false),
        (408, "", false),
        (429, r#"{"error":"invalid_grant"}"#, false),
        (500, r#"{"error":"invalid_grant"}"#, false),
        (503, "upstream unavailable: invalid_grant", false),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            let response = format!(
                "HTTP/1.1 {status} Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let failure = refresh_tokens_at(&client, &endpoint, "fixture", Duration::from_secs(5))
            .await
            .unwrap_err();
        server.await.unwrap();
        if failure.invalidate_session != expected {
            mismatches.push((status, body, failure.invalidate_session));
        }
    }
    assert!(
        mismatches.is_empty(),
        "unexpected invalidation decisions: {mismatches:?}"
    );
}
