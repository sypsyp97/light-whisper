use super::{poll_device_code_authorization_at, OpenaiCodexOauthDeviceCodeChallenge};
use serde_json::{json, Value};
use std::time::Duration;
#[path = "oauth_device_http_fixture.rs"]
mod http;
use http::{client, Fixture};

fn challenge() -> OpenaiCodexOauthDeviceCodeChallenge {
    serde_json::from_value(json!({"verificationUrl":"https://auth.openai.com/codex/device","userCode":"ABC","deviceAuthId":"fixture","intervalSecs":1})).unwrap()
}
fn authorized() -> Value {
    json!({"authorization_code":"fixture","code_verifier":"verifier"})
}

#[tokio::test]
async fn device_protocol_codex_pending_and_slowdown() {
    let http = Fixture::new(vec![
        (403, Value::Null),
        (404, Value::Null),
        (400, json!({"error":"authorization_pending"})),
        (400, json!({"error":"deviceauth_authorization_pending"})),
        (400, json!({"error":{"code":"authorization_pending"}})),
        (
            400,
            json!({"error":{"code":"deviceauth_authorization_pending"}}),
        ),
        (400, json!({"error":{"code":"slow_down"}})),
        (200, authorized()),
    ])
    .await;
    let answer = poll_device_code_authorization_at(
        &client(),
        &challenge(),
        &http.endpoint,
        Duration::from_secs(25),
    )
    .await
    .unwrap();
    assert_eq!(answer.authorization_code, "fixture");
    let times = http.times();
    assert_eq!(times.len(), 8);
    for gap in times.windows(2) {
        assert!(gap[1] - gap[0] >= Duration::from_secs(1));
    }
    assert!(times[7] - times[6] >= Duration::from_secs(6));
}

#[tokio::test]
async fn device_protocol_codex_explicit_errors_stop_polling() {
    for (status, error) in [
        (403, json!({"code":"access_denied"})),
        (404, json!("expired_token")),
        (400, json!("invalid_client")),
    ] {
        let http = Fixture::new(vec![(status, json!({"error":error})), (200, authorized())]).await;
        let result = poll_device_code_authorization_at(
            &client(),
            &challenge(),
            &http.endpoint,
            Duration::from_secs(5),
        )
        .await;
        assert!(result.is_err(), "explicit error accepted on {status}");
        assert_eq!(http.times().len(), 1);
    }
}

#[tokio::test]
async fn device_protocol_codex_deadline_stops_pending_retry() {
    let http = Fixture::new(vec![(403, Value::Null), (200, authorized())]).await;
    let result = poll_device_code_authorization_at(
        &client(),
        &challenge(),
        &http.endpoint,
        Duration::from_millis(100),
    )
    .await;
    assert!(result.is_err());
    assert!(http.times().len() <= 1, "poll sent after deadline");
}

#[tokio::test]
async fn device_protocol_codex_body_after_deadline_is_rejected() {
    let http =
        Fixture::new_with_body_delay(vec![(200, authorized())], Duration::from_secs(3)).await;
    let result = tokio::time::timeout(
        Duration::from_millis(2600),
        poll_device_code_authorization_at(
            &client(),
            &challenge(),
            &http.endpoint,
            Duration::from_millis(1700),
        ),
    )
    .await
    .expect("response body must respect the polling deadline");
    assert!(result.is_err(), "late authorized response accepted");
    assert_eq!(http.times().len(), 1);
}

#[tokio::test]
async fn device_protocol_codex_rejects_incomplete_authorization_and_unknown_errors() {
    for (status, body) in [
        (
            200,
            json!({"authorization_code":"","code_verifier":"verifier"}),
        ),
        (
            200,
            json!({"authorization_code":"fixture","code_verifier":" "}),
        ),
        (500, json!({"message":"unavailable"})),
    ] {
        let http = Fixture::new(vec![(status, body), (200, authorized())]).await;
        assert!(poll_device_code_authorization_at(
            &client(),
            &challenge(),
            &http.endpoint,
            Duration::from_secs(3)
        )
        .await
        .is_err());
        assert_eq!(http.times().len(), 1);
    }
}

#[tokio::test]
async fn device_protocol_codex_denial_and_expiry_have_distinct_safe_diagnostics() {
    let mut messages = Vec::new();
    for reason in ["access_denied", "expired_token", "invalid_client"] {
        let fixture_detail = "provider-private-fixture-detail";
        let http = Fixture::new(vec![(
            403,
            json!({"error":{"code":reason, "message":fixture_detail}}),
        )])
        .await;
        let message = poll_device_code_authorization_at(
            &client(),
            &challenge(),
            &http.endpoint,
            Duration::from_secs(3),
        )
        .await
        .unwrap_err();
        assert!(!message.contains(fixture_detail));
        assert!(
            !messages.contains(&message),
            "indistinguishable outcome for {reason}"
        );
        messages.push(message);
    }
}

#[tokio::test]
async fn device_protocol_codex_public_poll_deadline_is_fifteen_minutes() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
    let (client_finished, response_read) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = BufReader::new(socket);
        let mut length = None;
        loop {
            let mut line = String::new();
            assert!(socket.read_line(&mut line).await.unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some((key, value)) = line.split_once(':') {
                if key.eq_ignore_ascii_case("Content-Length") {
                    length = Some(value.trim().parse().unwrap());
                }
            }
        }
        socket
            .read_exact(&mut vec![0; length.unwrap()])
            .await
            .unwrap();
        socket
            .write_all(b"HTTP/1.1 403 Pending\r\nContent-Length: 4\r\n\r\nnull")
            .await
            .unwrap();
        // With connection pooling disabled, EOF confirms the client consumed the response.
        assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
        client_finished.send(()).unwrap();
        listener
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(0)
        .build()
        .unwrap();
    let mut issued = challenge();
    issued.interval_secs = 1200;
    let started = tokio::time::Instant::now();
    let poll = super::poll_device_code_authorization(&client, &issued, &endpoint);
    tokio::pin!(poll);
    tokio::select! {
        outcome = &mut poll => panic!("poll ended before pending response: {outcome:?}"),
        result = tokio::time::timeout(Duration::from_secs(3), response_read) => { result.unwrap().unwrap(); }
    }
    tokio::time::pause();
    let listener = server.await.unwrap();
    assert!(poll.await.is_err());
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_secs(900)..Duration::from_secs(901)).contains(&elapsed),
        "poll budget elapsed: {elapsed:?}"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(1), listener.accept())
            .await
            .is_err(),
        "unexpected retry"
    );
}
