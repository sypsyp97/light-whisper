use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use rand::{distributions::Alphanumeric, rngs::OsRng, Rng};
use serde::de::{self, DeserializeOwned, Deserializer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri_plugin_keyring::KeyringExt;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::services::llm_provider::KEYRING_SERVICE;
use crate::state::oauth_session::{OAuthLoginOperation, OAuthSessionState};
use crate::utils::paths;

#[derive(Debug, Deserialize)]
pub(super) struct OAuthTokenResponse {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub id_token: Option<String>,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
}

pub(super) const TOKEN_HTTP_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const OAUTH_TIMEOUT_SECS: u64 = 5 * 60;
pub(super) const REFRESH_SKEW_SECS: u64 = 60;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_REQUEST_LINE_BYTES: usize = 8 * 1024;

#[derive(Debug)]
pub(super) struct OAuthCallback {
    pub code: String,
    pub client_id: Option<String>,
    pub stream: TcpStream,
}

pub(super) struct CallbackListeners {
    pub ipv4: TcpListener,
    pub ipv6: Option<TcpListener>,
    pub port: u16,
}

impl CallbackListeners {
    pub(super) fn single(ipv4: TcpListener) -> Self {
        let port = ipv4.local_addr().map(|a| a.port()).unwrap_or(0);
        Self {
            ipv4,
            ipv6: None,
            port,
        }
    }

    pub(super) async fn bind_dual(preferred_port: u16) -> Result<Self, String> {
        for preferred in [Some(preferred_port), None] {
            for _ in 0..8 {
                let ipv4 = match TcpListener::bind(("127.0.0.1", preferred.unwrap_or(0))).await {
                    Ok(l) => l,
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && preferred.is_some() => {
                        break
                    }
                    Err(e) => return Err(format!("启动 OAuth IPv4 回调服务失败: {e}")),
                };
                let port = ipv4
                    .local_addr()
                    .map_err(|e| format!("读取 OAuth 回调端口失败: {e}"))?
                    .port();
                match TcpListener::bind(("::1", port)).await {
                    Ok(ipv6) => {
                        return Ok(Self {
                            ipv4,
                            ipv6: Some(ipv6),
                            port,
                        })
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::AddrNotAvailable | std::io::ErrorKind::Unsupported
                        ) || matches!(e.raw_os_error(), Some(10047) | Some(10049)) =>
                    {
                        return Ok(Self {
                            ipv4,
                            ipv6: None,
                            port,
                        });
                    }
                    Err(e) => return Err(format!("启动 OAuth IPv6 回调服务失败: {e}")),
                }
            }
        }
        Err("启动 OAuth 回调服务失败：无法同时占用本地回调端口。".to_string())
    }

    async fn accept(&self, label: &str) -> Result<TcpStream, String> {
        if let Some(ipv6) = &self.ipv6 {
            tokio::select! {
                r = self.ipv4.accept() => r.map(|(s, _)| s).map_err(|e| format!("接受 {label} IPv4 回调失败: {e}")),
                r = ipv6.accept() => r.map(|(s, _)| s).map_err(|e| format!("接受 {label} IPv6 回调失败: {e}")),
            }
        } else {
            self.ipv4
                .accept()
                .await
                .map(|(s, _)| s)
                .map_err(|e| format!("接受 {label} 回调失败: {e}"))
        }
    }
}

pub(super) fn deserialize_interval_secs<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::Number(n) => n
            .as_u64()
            .ok_or_else(|| de::Error::custom("interval must be a positive integer")),
        serde_json::Value::String(s) => s
            .trim()
            .parse()
            .map_err(|e| de::Error::custom(format!("invalid interval: {e}"))),
        serde_json::Value::Null => Ok(0),
        _ => Err(de::Error::custom("interval must be a string or number")),
    }
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn is_expiring(expires_at_ms: Option<u64>) -> bool {
    expires_at_ms.is_some_and(|exp| exp <= now_ms().saturating_add(REFRESH_SKEW_SECS * 1000))
}

pub(super) fn base64_url_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) fn decode_jwt_claims<T: DeserializeOwned>(jwt: &str) -> Option<T> {
    let mut parts = jwt.split('.');
    let (h, p, s) = (parts.next()?, parts.next()?, parts.next()?);
    if h.is_empty() || p.is_empty() || s.is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(p)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(super) fn generate_pkce_pair() -> (String, String) {
    let verifier: String = OsRng
        .sample_iter(&Alphanumeric)
        .take(64)
        .map(char::from)
        .collect();
    let challenge = base64_url_encode(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

pub(super) fn generate_state() -> String {
    let bytes: Vec<u8> = rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(48)
        .collect();
    base64_url_encode(&bytes)
}

pub(super) fn encode_prefixed(prefix: &str, value: &str) -> Option<String> {
    let v = value.trim();
    (!v.is_empty()).then(|| format!("{prefix}{v}"))
}

pub(super) fn decode_prefixed(prefix: &str, input: &str) -> Option<String> {
    let v = input.trim().strip_prefix(prefix)?.trim();
    (!v.is_empty()).then(|| v.to_string())
}

pub(super) fn form_encode(pairs: &[(&str, &str)], err_label: &str) -> Result<String, String> {
    Ok(reqwest::Url::parse_with_params("http://localhost", pairs)
        .map_err(|e| format!("{err_label}: {e}"))?
        .query()
        .unwrap_or_default()
        .to_string())
}

pub(super) fn read_session_meta_at<T: DeserializeOwned>(
    path: &Path,
    label: &str,
) -> Result<Option<T>, String> {
    let err = || format!("读取 {label} 元数据失败");
    match std::fs::read_to_string(path) {
        Ok(raw) => {
            let value: serde_json::Value = serde_json::from_str(&raw).map_err(|_| err())?;
            let obj = value.as_object().ok_or_else(err)?;
            if !obj.keys().any(|k| {
                matches!(
                    k.as_str(),
                    "logged_out" | "expires_at_ms" | "account_id" | "email" | "plan_type"
                )
            }) {
                return Err(err());
            }
            serde_json::from_value(value).map(Some).map_err(|_| err())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(err()),
    }
}

pub(super) fn write_metadata_at<T: Serialize>(
    path: &Path,
    metadata: &T,
    label: &str,
) -> Result<(), String> {
    let raw = serde_json::to_vec(metadata).map_err(|_| format!("序列化 {label} 元数据失败"))?;
    paths::atomic_write(path, &raw).map_err(|_| format!("保存 {label} 元数据失败"))
}

pub(super) fn delete_keyring_password(
    app: &tauri::AppHandle,
    user: &str,
    desc: &str,
) -> Result<(), String> {
    match app.keyring().delete_password(KEYRING_SERVICE, user) {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(format!("{desc} 失败")),
    }
}

pub(super) fn load_refresh_token(app: &tauri::AppHandle, user: &str) -> Option<String> {
    app.keyring()
        .get_password(KEYRING_SERVICE, user)
        .ok()
        .flatten()
        .filter(|v| !v.trim().is_empty())
}

pub(super) fn load_legacy_session<T: DeserializeOwned>(
    app: &tauri::AppHandle,
    user: &str,
) -> Option<T> {
    app.keyring()
        .get_password(KEYRING_SERVICE, user)
        .ok()
        .flatten()
        .and_then(|r| serde_json::from_str(&r).ok())
}

pub(super) fn set_keyring_password(
    app: &tauri::AppHandle,
    user: &str,
    token: &str,
    label: &str,
) -> Result<(), String> {
    app.keyring()
        .set_password(KEYRING_SERVICE, user, token)
        .map_err(|_| format!("保存 {label} refresh token 失败"))
}

pub(super) fn clear_session_storage(
    app: &tauri::AppHandle,
    meta_path: &Path,
    legacy_user: &str,
    refresh_user: &str,
    label: &str,
    tombstone: Result<(), String>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for res in [
        tombstone,
        delete_keyring_password(app, legacy_user, &format!("删除 {label} legacy 会话")),
        delete_keyring_password(app, refresh_user, &format!("删除 {label} refresh token")),
    ] {
        if let Err(e) = res {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        if let Err(e) = std::fs::remove_file(meta_path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                errors.push(format!("删除 {label} 元数据失败"));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

pub(super) fn oauth_http_error(prefix: &str, status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        for key in ["error_description", "error"] {
            if let Some(msg) = v[key].as_str().filter(|s| !s.trim().is_empty()) {
                return format!("{prefix}: {msg}");
            }
        }
    }
    format!("{prefix} {status}: {body}")
}

pub(super) async fn post_form_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    pairs: &[(&str, &str)],
    err_prefix: &str,
    parse_prefix: &str,
    parse_oauth_error: bool,
) -> Result<T, String> {
    let response = client
        .post(url)
        .timeout(TOKEN_HTTP_TIMEOUT)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_encode(pairs, "构造 OAuth 表单失败")?)
        .send()
        .await
        .map_err(|e| format!("{err_prefix}: {e}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(if parse_oauth_error {
            oauth_http_error(err_prefix, status, &body)
        } else {
            format!("{err_prefix} {status}: {body}")
        });
    }
    response
        .json()
        .await
        .map_err(|e| format!("{parse_prefix}: {e}"))
}

pub(super) fn sync_runtime_session<S: Clone>(
    slot: &OAuthSessionState<S>,
    loaded: Option<S>,
    label: &str,
) -> Option<S> {
    let login = slot.begin_login();
    let result = loaded.map_or(Ok(false), |s| slot.commit(login.token(), s, |_| Ok(())));
    drop(login);
    if let Err(e) = result {
        log::warn!("恢复 {label} 会话失败: {e}");
    }
    slot.read()
}

pub(super) async fn start_device_code_challenge<S: Clone, C, Fut>(
    slot: &OAuthSessionState<S>,
    label: &str,
    request: Fut,
    validate_and_bind: impl Fn(&C) -> Option<(String, &str)>,
) -> Result<C, String>
where
    Fut: std::future::Future<Output = Result<C, String>>,
{
    let login = slot.begin_login_after_refresh().await;
    let challenge = request.await?;
    let (binding, url) =
        validate_and_bind(&challenge).ok_or_else(|| format!("{label} 设备码响应无效，请重试。"))?;
    if !slot.publish_challenge(login.token(), binding)? {
        return Err(format!("{label} 设备码登录已被更新的操作取代，请重试。"));
    }
    drop(login);
    if let Err(e) = webbrowser::open(url) {
        log::warn!("打开 {label} 设备码验证页失败，前端将展示 URL: {e}");
    }
    Ok(challenge)
}

pub(super) fn claim_device_code_challenge<'a, S: Clone>(
    slot: &'a OAuthSessionState<S>,
    label: &str,
    binding: Option<String>,
) -> Result<OAuthLoginOperation<'a, S>, String> {
    let expired = || format!("{label} 设备码已失效，请重新开始登录。");
    let binding = binding.ok_or_else(expired)?;
    slot.claim_challenge(&binding).ok_or_else(expired)
}

pub(super) fn oauth_error_code(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v["error"]
                .as_str()
                .or_else(|| v["error"]["code"].as_str())
                .map(str::to_string)
        })
}

pub(super) fn is_reauth_error_code(code: &str) -> bool {
    matches!(
        code,
        "invalid_grant"
            | "invalid_refresh_token"
            | "token_expired"
            | "refresh_token_expired"
            | "refresh_token_reused"
            | "refresh_token_invalidated"
    )
}

pub(super) fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn callback_html(title: &str, message: &str, auto_close: bool) -> String {
    let script = if auto_close {
        "<script>setTimeout(() => window.close(), 1200)</script>"
    } else {
        ""
    };
    let (title, message) = (html_escape(title), html_escape(message));
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title}</title><style>body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#111827;color:#f9fafb;font-family:-apple-system,BlinkMacSystemFont,'SF Pro Text','PingFang SC','Helvetica Neue','Segoe UI','Microsoft YaHei UI',system-ui,sans-serif;font-weight:400;letter-spacing:-.008em;text-align:center}}h1{{margin:0;font-size:34px;line-height:1.2;font-weight:700;letter-spacing:-.02em}}p{{margin:0;font-size:21px;line-height:1.65;white-space:pre-wrap}}</style></head><body><div style=\"max-width:680px;padding:48px 32px;display:flex;flex-direction:column;align-items:center;gap:18px;\"><h1>{title}</h1><p>{message}</p></div>{script}</body></html>"
    )
}

pub(super) async fn respond_with_html(
    stream: &mut TcpStream,
    status_line: &str,
    html: &str,
) -> Result<(), String> {
    let body = html.as_bytes();
    let head = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| format!("写入 OAuth 回调响应失败: {e}"))?;
    stream
        .write_all(body)
        .await
        .map_err(|e| format!("写入 OAuth 回调响应体失败: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("刷新 OAuth 回调响应失败: {e}"))
}

pub(super) async fn read_callback_url(stream: &mut TcpStream) -> Option<reqwest::Url> {
    let mut line = Vec::new();
    let mut reader = BufReader::new(stream).take((MAX_REQUEST_LINE_BYTES + 1) as u64);
    let count = tokio::time::timeout(REQUEST_TIMEOUT, reader.read_until(b'\n', &mut line))
        .await
        .ok()?
        .ok()?;
    if count > MAX_REQUEST_LINE_BYTES || !line.ends_with(b"\n") {
        return None;
    }
    let mut parts = std::str::from_utf8(&line).ok()?.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let path = parts.next()?;
    if !path.starts_with('/') || path.starts_with("//") {
        return None;
    }
    if !matches!(parts.next()?, "HTTP/1.0" | "HTTP/1.1") || parts.next().is_some() {
        return None;
    }
    reqwest::Url::parse(&format!("http://localhost{path}")).ok()
}

pub(super) async fn wait_for_callback_with_timeout(
    listeners: CallbackListeners,
    callback_path: &str,
    expected_state: String,
    timeout: Duration,
    label: &str,
    format_error: fn(&str, Option<&str>) -> String,
) -> Result<OAuthCallback, String> {
    tokio::time::timeout(timeout, async {
        loop {
            let mut stream = listeners.accept(label).await?;
            let Some(url) = read_callback_url(&mut stream).await else {
                continue;
            };
            if url.path() != callback_path {
                let _ = respond_with_html(
                    &mut stream,
                    "404 Not Found",
                    &callback_html("Invalid Callback", "Unexpected callback path.", false),
                )
                .await;
                continue;
            }
            let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
            if query.get("state").map(String::as_str).unwrap_or_default() != expected_state {
                let _ = respond_with_html(
                    &mut stream,
                    "400 Bad Request",
                    &callback_html(
                        "State Mismatch",
                        "Login state does not match the original request.",
                        false,
                    ),
                )
                .await;
                continue;
            }
            if let Some(error_code) = query.get("error") {
                let msg = format_error(
                    error_code,
                    query.get("error_description").map(String::as_str),
                );
                let _ = respond_with_html(
                    &mut stream,
                    "200 OK",
                    &callback_html("Authorization Failed", &msg, false),
                )
                .await;
                return Err(msg);
            }
            let Some(code) = query.get("code").cloned().filter(|v| !v.trim().is_empty()) else {
                let _ = respond_with_html(
                    &mut stream,
                    "400 Bad Request",
                    &callback_html(
                        "Missing Code",
                        "Authorization code was not returned.",
                        false,
                    ),
                )
                .await;
                continue;
            };
            return Ok(OAuthCallback {
                code,
                client_id: query.get("client_id").cloned(),
                stream,
            });
        }
    })
    .await
    .map_err(|_| format!("等待 {label} 回调超时，请重试。"))?
}
