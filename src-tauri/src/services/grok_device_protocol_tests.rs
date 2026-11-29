use super::{poll_device_code_token_at, request_device_code_at, GrokBuildOauthDeviceCodeChallenge};
use serde_json::{json, Value};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
#[path = "oauth_device_http_fixture.rs"]
mod http;
use http::{client, Fixture};

const PLAIN: &str = "https://auth.x.ai/device";
const COMPLETE: &str = "https://accounts.x.ai/device?user_code=ABC";

fn response() -> Value {
    json!({"user_code":"ABC","device_code":"device-fixture","verification_uri":PLAIN,"verification_uri_complete":COMPLETE,"expires_in":1800})
}

async fn request(body: Value) -> Result<GrokBuildOauthDeviceCodeChallenge, String> {
    let http = Fixture::new(vec![(200, body)]).await;
    request_device_code_at(&client(), &http.endpoint).await
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn challenge(expiry: Option<u64>) -> GrokBuildOauthDeviceCodeChallenge {
    let mut value = json!({"verificationUrl":PLAIN,"userCode":"ABC","deviceCode":"device-fixture","intervalSecs":1});
    if let Some(expiry) = expiry {
        value["expiresAtMs"] = expiry.into();
    }
    serde_json::from_value(value).unwrap()
}

#[tokio::test]
async fn device_protocol_grok_challenge_metadata() {
    for interval in [None, Some(0), Some(7)] {
        let mut body = response();
        if let Some(interval) = interval {
            body["interval"] = interval.into();
        }
        let before = now_ms();
        let issued = request(body).await.unwrap();
        let after = now_ms();
        assert_eq!(issued.verification_url, COMPLETE);
        assert_eq!(
            issued.interval_secs,
            interval.filter(|n| *n > 0).unwrap_or(5)
        );
        let wire = serde_json::to_value(issued).unwrap();
        let expiry = wire["expiresAtMs"]
            .as_u64()
            .expect("server challenge deadline");
        assert!((before + 1_800_000..=after + 1_800_000).contains(&expiry));
    }
}

#[tokio::test]
async fn device_protocol_grok_safe_urls_and_nonempty_codes() {
    let mut password_only = reqwest::Url::parse(PLAIN).unwrap();
    password_only.set_password(Some("fixture-value")).unwrap();
    let mut with_username = password_only.clone();
    with_username.set_username("fixture-user").unwrap();
    for invalid in [
        "http://auth.x.ai/device",
        "https://auth.x.ai:444/device",
        with_username.as_str(),
        password_only.as_str(),
        "https://auth.x.ai.example.invalid/device",
    ] {
        let mut body = response();
        body["verification_uri_complete"] = invalid.into();
        assert_eq!(request(body.clone()).await.unwrap().verification_url, PLAIN);
        body["verification_uri"] = invalid.into();
        assert!(
            request(body).await.is_err(),
            "unsafe verification URL accepted: {invalid}"
        );
    }
    for key in ["user_code", "device_code"] {
        let mut body = response();
        body[key] = " ".into();
        assert!(request(body).await.is_err(), "empty {key}");
    }
}

#[tokio::test]
async fn device_protocol_grok_poll_schedule() {
    let http = Fixture::new(vec![
        (400, json!({"error":"authorization_pending"})),
        (400, json!({"error":"slow_down"})),
        (200, json!({"access_token":"fixture"})),
    ])
    .await;
    let start = Instant::now();
    let token = poll_device_code_token_at(
        &client(),
        &challenge(None),
        &http.endpoint,
        Duration::from_secs(20),
    )
    .await
    .unwrap();
    assert_eq!(token.access_token, "fixture");
    let times = http.times();
    assert_eq!(times.len(), 3);
    assert!(
        times[0] - start >= Duration::from_secs(1),
        "first poll occurred early"
    );
    assert!(times[1] - times[0] >= Duration::from_secs(1));
    assert!(times[2] - times[1] >= Duration::from_secs(6));
}

#[tokio::test]
async fn device_protocol_grok_expired_or_short_lived_challenge_never_polls() {
    for (expires, bound) in [
        (Some(now_ms() - 1000), Duration::from_secs(10)),
        (Some(now_ms() + 250), Duration::from_secs(10)),
        (None, Duration::from_millis(100)),
    ] {
        let http = Fixture::new(vec![(200, json!({"access_token":"fixture"}))]).await;
        let result =
            poll_device_code_token_at(&client(), &challenge(expires), &http.endpoint, bound).await;
        assert!(result.is_err());
        assert!(http.times().is_empty());
    }
}

#[tokio::test]
async fn device_protocol_grok_body_after_deadline_is_rejected() {
    let http = Fixture::new_with_body_delay(
        vec![(200, json!({"access_token":"fixture"}))],
        Duration::from_secs(3),
    )
    .await;
    let result = tokio::time::timeout(
        Duration::from_millis(2600),
        poll_device_code_token_at(
            &client(),
            &challenge(None),
            &http.endpoint,
            Duration::from_millis(1700),
        ),
    )
    .await
    .expect("response body must respect the polling deadline");
    assert!(result.is_err(), "late authorized response accepted");
    assert_eq!(http.times().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn device_protocol_grok_legacy_lifetime_and_long_interval() {
    // Waiting for the first poll must expire a legacy payload after 15 minutes,
    // even when the enclosing request budget allows a longer server-issued TTL.
    let http = Fixture::new(vec![(200, json!({"access_token": "fixture"}))]).await;
    let mut old = challenge(None);
    old.interval_secs = 1200;
    let started = tokio::time::Instant::now();
    assert!(
        poll_device_code_token_at(&client(), &old, &http.endpoint, Duration::from_secs(1800))
            .await
            .is_err()
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(900) && elapsed < Duration::from_secs(901),
        "legacy expiry elapsed: {elapsed:?}"
    );
    assert!(http.times().is_empty());
}

#[tokio::test]
async fn device_protocol_grok_failed_challenge_and_legacy_response() {
    let http = Fixture::new(vec![(503, response())]).await;
    assert!(request_device_code_at(&client(), &http.endpoint)
        .await
        .is_err());

    let mut body = response();
    body.as_object_mut().unwrap().remove("expires_in");
    let before = now_ms();
    let issued = request(body).await.unwrap();
    let after = now_ms();
    let expiry = serde_json::to_value(issued).unwrap()["expiresAtMs"]
        .as_u64()
        .unwrap();
    assert!((before + 900_000..=after + 900_000).contains(&expiry));
}

#[tokio::test]
async fn device_protocol_grok_terminal_poll_error_stops() {
    let http = Fixture::new(vec![
        (400, json!({"error":"access_denied"})),
        (200, json!({"access_token":"fixture"})),
    ])
    .await;
    assert!(poll_device_code_token_at(
        &client(),
        &challenge(None),
        &http.endpoint,
        Duration::from_secs(5)
    )
    .await
    .is_err());
    assert_eq!(http.times().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn device_protocol_grok_zero_interval_uses_five_second_default() {
    let http = Fixture::new(vec![(200, json!({"access_token": "fixture"}))]).await;
    let mut old = challenge(None);
    old.interval_secs = 0;
    let started = tokio::time::Instant::now();
    assert!(
        poll_device_code_token_at(&client(), &old, &http.endpoint, Duration::from_secs(4))
            .await
            .is_err()
    );
    assert!(started.elapsed() >= Duration::from_secs(4));
    assert!(http.times().is_empty());
}

#[tokio::test(start_paused = true)]
async fn device_protocol_grok_public_poll_caps_long_server_expiry_at_one_day() {
    let http = Fixture::new(vec![(500, Value::Null)]).await;
    // Any accidental CONNECT goes to this local proxy, never to the provider.
    let client = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all(&http.endpoint).unwrap())
        .build()
        .unwrap();
    let mut issued = challenge(Some(u64::MAX));
    issued.interval_secs = 48 * 60 * 60;
    let started = tokio::time::Instant::now();
    assert!(super::poll_device_code_token(&client, &issued)
        .await
        .is_err());
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_secs(86_400)..Duration::from_secs(86_401)).contains(&elapsed),
        "poll budget elapsed: {elapsed:?}"
    );
    assert!(http.times().is_empty());
}
