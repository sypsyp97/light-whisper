use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri_plugin_keyring::KeyringExt;
use tokio::net::TcpListener;

#[cfg(test)]
use tokio::io::AsyncWriteExt;

use super::oauth_callback::{
    self as oauth, callback_html, decode_jwt_claims, decode_prefixed, deserialize_interval_secs,
    encode_prefixed, form_encode, generate_pkce_pair, generate_state, is_expiring, now_ms,
    oauth_http_error, post_form_json, respond_with_html, CallbackListeners, OAuthCallback,
    OAuthTokenResponse as TokenResponse, OAUTH_TIMEOUT_SECS, TOKEN_HTTP_TIMEOUT,
};
use crate::services::llm_provider::KEYRING_SERVICE;
use crate::state::oauth_session::OAuthOperation;
use crate::state::user_profile::{LlmProviderConfig, XaiAuthMode};
use crate::state::AppState;
use crate::utils::paths;

const XAI_PROVIDER: &str = "xai";
const CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
const AUTHORIZE_URL: &str = "https://auth.x.ai/oauth2/authorize";
const TOKEN_URL: &str = "https://auth.x.ai/oauth2/token";
const DEVICE_CODE_URL: &str = "https://auth.x.ai/oauth2/device/code";
const SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";
const CALLBACK_HOST: &str = "127.0.0.1";
const CALLBACK_PORT: u16 = 56121;
const CALLBACK_PATH: &str = "/callback";
const REDIRECT_URI: &str = "http://127.0.0.1:56121/callback";
const SESSION_KEYRING_USER: &str = "grok-build-oauth";
const SESSION_REFRESH_TOKEN_KEYRING_USER: &str = "grok-build-oauth-refresh-token";
const LABEL: &str = "Grok Build OAuth";
pub const GROK_BUILD_OAUTH_PREFIX: &str = "grok-build-oauth:";
pub const GROK_BUILD_RESPONSES_URL: &str = "https://cli-chat-proxy.grok.com/v1/responses";
pub const GROK_BUILD_MODELS_URL: &str = "https://cli-chat-proxy.grok.com/v1/models";
pub const XAI_API_MODELS_URL: &str = "https://api.x.ai/v1/models";
pub const GROK_CLI_USER_AGENT: &str = "xai-grok-cli";
pub const GROK_CLI_CLIENT_IDENTIFIER: &str = "grok-shell";
pub const GROK_CLI_TOKEN_AUTH: &str = "xai-grok-cli";
pub const GROK_CLI_CLIENT_VERSION: &str = "0.2.114";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GrokBuildOauthSession {
    pub id_token: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_ms: Option<u64>,
    pub account_id: Option<String>,
    pub email: Option<String>,
    pub plan_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GrokBuildOauthStatus {
    pub logged_in: bool,
    pub email: Option<String>,
    pub plan_type: Option<String>,
    pub account_id: Option<String>,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrokBuildOauthDeviceCodeChallenge {
    pub verification_url: String,
    pub user_code: String,
    pub device_code: String,
    pub interval_secs: u64,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    #[serde(alias = "usercode")]
    user_code: String,
    #[serde(default, alias = "verification_url")]
    verification_uri: Option<String>,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default, deserialize_with = "deserialize_interval_secs")]
    interval: u64,
}

#[derive(Debug, Deserialize, Default)]
struct JwtClaims {
    #[serde(default)]
    exp: Option<u64>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    sub: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    plan_type: Option<String>,
    #[serde(default)]
    plan: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedGrokBuildOauthSession {
    #[serde(default)]
    pub logged_out: bool,
    pub expires_at_ms: Option<u64>,
    pub account_id: Option<String>,
    pub email: Option<String>,
    pub plan_type: Option<String>,
}

struct RefreshFailure {
    message: String,
    invalidate_session: bool,
}

fn device_challenge_binding(challenge: &GrokBuildOauthDeviceCodeChallenge) -> String {
    format!("{}\0{}", challenge.device_code, challenge.user_code)
}

fn make_status(session: Option<&GrokBuildOauthSession>) -> GrokBuildOauthStatus {
    session.map_or_else(GrokBuildOauthStatus::default, |s| GrokBuildOauthStatus {
        logged_in: true,
        email: s.email.clone(),
        plan_type: s.plan_type.clone(),
        account_id: s.account_id.clone(),
        expires_at_ms: s.expires_at_ms,
    })
}

fn session_meta_path() -> PathBuf {
    paths::get_data_dir().join("grok_build_oauth_session.json")
}

fn read_session_meta_at(path: &Path) -> Result<Option<PersistedGrokBuildOauthSession>, String> {
    oauth::read_session_meta_at(path, LABEL)
}

fn write_metadata_at(path: &Path, metadata: &PersistedGrokBuildOauthSession) -> Result<(), String> {
    oauth::write_metadata_at(path, metadata, LABEL)
}

fn write_logout_tombstone() -> Result<(), String> {
    write_metadata_at(
        &session_meta_path(),
        &PersistedGrokBuildOauthSession {
            logged_out: true,
            ..Default::default()
        },
    )
}

fn load_session_from_storage(app_handle: &tauri::AppHandle) -> Option<GrokBuildOauthSession> {
    let meta = match read_session_meta_at(&session_meta_path()) {
        Ok(m) => m,
        Err(_) => {
            log::warn!("忽略不可读的 {LABEL} 元数据");
            return None;
        }
    };
    if meta.as_ref().is_some_and(|m| m.logged_out) {
        return None;
    }
    if let (Some(meta), Some(refresh_token)) = (
        meta.as_ref(),
        oauth::load_refresh_token(app_handle, SESSION_REFRESH_TOKEN_KEYRING_USER),
    ) {
        return Some(GrokBuildOauthSession {
            refresh_token,
            expires_at_ms: meta.expires_at_ms,
            account_id: meta.account_id.clone(),
            email: meta.email.clone(),
            plan_type: meta.plan_type.clone(),
            ..Default::default()
        });
    }
    oauth::load_legacy_session::<GrokBuildOauthSession>(app_handle, SESSION_KEYRING_USER)
        .filter(|s| !s.access_token.trim().is_empty() && !s.refresh_token.trim().is_empty())
}

fn write_session_meta(s: &GrokBuildOauthSession) -> Result<(), String> {
    write_metadata_at(
        &session_meta_path(),
        &PersistedGrokBuildOauthSession {
            logged_out: false,
            expires_at_ms: s.expires_at_ms,
            account_id: s.account_id.clone(),
            email: s.email.clone(),
            plan_type: s.plan_type.clone(),
        },
    )
}

fn save_session_to_storage(
    app_handle: &tauri::AppHandle,
    s: &GrokBuildOauthSession,
) -> Result<(), String> {
    write_logout_tombstone()?;
    app_handle
        .keyring()
        .set_password(
            KEYRING_SERVICE,
            SESSION_REFRESH_TOKEN_KEYRING_USER,
            &s.refresh_token,
        )
        .map_err(|_| format!("保存 {LABEL} refresh token 失败"))?;
    oauth::delete_keyring_password(
        app_handle,
        SESSION_KEYRING_USER,
        &format!("删除 {LABEL} legacy 会话"),
    )?;
    write_session_meta(s)
}

fn clear_session_from_storage(app_handle: &tauri::AppHandle) -> Result<(), String> {
    oauth::clear_session_storage(
        app_handle,
        &session_meta_path(),
        SESSION_KEYRING_USER,
        SESSION_REFRESH_TOKEN_KEYRING_USER,
        LABEL,
        write_logout_tombstone(),
    )
}

fn enrich_session_from_tokens(session: &mut GrokBuildOauthSession) {
    let claims = decode_jwt_claims::<JwtClaims>(&session.id_token)
        .or_else(|| decode_jwt_claims(&session.access_token));
    if let Some(c) = claims {
        session.email = c
            .email
            .or(c.preferred_username)
            .or_else(|| session.email.take());
        session.account_id = c.sub.or_else(|| session.account_id.take());
        session.plan_type = c.plan_type.or(c.plan).or_else(|| session.plan_type.take());
        if session.expires_at_ms.is_none() {
            session.expires_at_ms = c.exp.map(|e| e.saturating_mul(1000));
        }
    }
}

pub fn encode_grok_build_oauth_access_token(access_token: &str) -> Option<String> {
    encode_prefixed(GROK_BUILD_OAUTH_PREFIX, access_token)
}

pub fn decode_grok_build_oauth_access_token(input: &str) -> Option<String> {
    decode_prefixed(GROK_BUILD_OAUTH_PREFIX, input)
}

pub fn is_grok_build_oauth_origin_auth(input: &str) -> bool {
    decode_grok_build_oauth_access_token(input).is_some()
}

pub fn resolve_image_support_for_request(api_key: &str, observed: Option<bool>) -> Option<bool> {
    if observed.is_none() && is_grok_build_oauth_origin_auth(api_key) {
        Some(false)
    } else {
        observed
    }
}

pub fn effective_xai_auth_mode(stored_mode: Option<XaiAuthMode>, logged_in: bool) -> XaiAuthMode {
    stored_mode.unwrap_or(if logged_in {
        XaiAuthMode::Oauth
    } else {
        XaiAuthMode::ApiKey
    })
}

fn format_callback_error(error_code: &str, description: Option<&str>) -> String {
    match description.filter(|v| !v.trim().is_empty()) {
        Some(desc) => format!("{LABEL} 登录失败: {desc}"),
        None => format!("{LABEL} 登录失败: {error_code}"),
    }
}

async fn wait_for_callback(
    listener: TcpListener,
    expected_state: String,
) -> Result<OAuthCallback, String> {
    wait_for_callback_with_timeout(
        listener,
        expected_state,
        Duration::from_secs(OAUTH_TIMEOUT_SECS),
    )
    .await
}

async fn wait_for_callback_with_timeout(
    listener: TcpListener,
    expected_state: String,
    timeout: Duration,
) -> Result<OAuthCallback, String> {
    oauth::wait_for_callback_with_timeout(
        CallbackListeners::single(listener),
        CALLBACK_PATH,
        expected_state,
        timeout,
        LABEL,
        format_callback_error,
    )
    .await
}

async fn request_device_code(
    client: &reqwest::Client,
) -> Result<GrokBuildOauthDeviceCodeChallenge, String> {
    let payload: DeviceCodeResponse = post_form_json(
        client,
        DEVICE_CODE_URL,
        &[("client_id", CLIENT_ID), ("scope", SCOPE)],
        "请求 Grok Build 设备码失败",
        "解析 Grok Build 设备码响应失败",
        true,
    )
    .await?;
    let verification_url = payload
        .verification_uri
        .filter(|v| !v.trim().is_empty())
        .or(payload.verification_uri_complete)
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| "Grok Build 设备码响应缺少验证地址".to_string())?;
    Ok(GrokBuildOauthDeviceCodeChallenge {
        verification_url,
        user_code: payload.user_code,
        device_code: payload.device_code,
        interval_secs: payload.interval.max(1),
    })
}

async fn poll_device_code_token(
    client: &reqwest::Client,
    challenge: &GrokBuildOauthDeviceCodeChallenge,
) -> Result<TokenResponse, String> {
    let max_wait = Duration::from_secs(15 * 60);
    let mut interval = Duration::from_secs(challenge.interval_secs.clamp(1, 30));
    let start = Instant::now();
    loop {
        let response = client
            .post(TOKEN_URL)
            .timeout(TOKEN_HTTP_TIMEOUT)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form_encode(
                &[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("device_code", &challenge.device_code),
                    ("client_id", CLIENT_ID),
                ],
                "构造 OAuth 表单失败",
            )?)
            .send()
            .await
            .map_err(|e| format!("轮询 Grok Build 设备码授权失败: {e}"))?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if status.is_success() {
            return serde_json::from_str(&body)
                .map_err(|e| format!("解析 Grok Build 设备码 token 响应失败: {e}"));
        }
        match oauth::oauth_error_code(&body).as_deref() {
            Some("authorization_pending") => {}
            Some("slow_down") => interval = interval.saturating_add(Duration::from_secs(5)),
            _ => return Err(oauth_http_error("Grok Build 设备码授权失败", status, &body)),
        }
        if start.elapsed() >= max_wait {
            return Err("Grok Build 设备码登录超时，请重新开始登录。".to_string());
        }
        tokio::time::sleep(interval.min(max_wait.saturating_sub(start.elapsed()))).await;
    }
}

async fn refresh_tokens_at(
    client: &reqwest::Client,
    endpoint: &str,
    refresh_token: &str,
    timeout: Duration,
) -> Result<TokenResponse, RefreshFailure> {
    let fail = |message, invalidate_session| RefreshFailure {
        message,
        invalidate_session,
    };
    let form = form_encode(
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", CLIENT_ID),
        ],
        "构造 OAuth 表单失败",
    )
    .map_err(|m| fail(m, false))?;
    let response = client
        .post(endpoint)
        .timeout(timeout)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await
        .map_err(|e| fail(format!("刷新 {LABEL} token 失败: {e}"), false))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let invalidate = status != reqwest::StatusCode::TOO_MANY_REQUESTS
            && (status.is_client_error() || body.to_ascii_lowercase().contains("invalid_grant"));
        return Err(fail(
            oauth_http_error(&format!("刷新 {LABEL} token 失败"), status, &body),
            invalidate,
        ));
    }
    response
        .json()
        .await
        .map_err(|e| fail(format!("解析刷新 token 响应失败: {e}"), false))
}

fn session_from_token_response(
    token: TokenResponse,
    previous: Option<&GrokBuildOauthSession>,
) -> Result<GrokBuildOauthSession, String> {
    let access_token = token.access_token.trim().to_string();
    if access_token.is_empty() {
        return Err("OAuth 响应缺少 access_token，无法继续。".to_string());
    }
    let refresh_token = token
        .refresh_token
        .filter(|v| !v.trim().is_empty())
        .or_else(|| previous.map(|s| s.refresh_token.clone()))
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| "OAuth 响应缺少 refresh_token，无法继续。".to_string())?;
    let mut session = GrokBuildOauthSession {
        id_token: token
            .id_token
            .filter(|v| !v.trim().is_empty())
            .or_else(|| previous.map(|s| s.id_token.clone()))
            .unwrap_or_default(),
        access_token,
        refresh_token,
        expires_at_ms: token
            .expires_in
            .map(|e| now_ms().saturating_add(e * 1000))
            .or_else(|| previous.and_then(|s| s.expires_at_ms)),
        account_id: previous.and_then(|s| s.account_id.clone()),
        email: previous.and_then(|s| s.email.clone()),
        plan_type: previous.and_then(|s| s.plan_type.clone()),
    };
    enrich_session_from_tokens(&mut session);
    Ok(session)
}

fn persist_login_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    operation: OAuthOperation,
    session: GrokBuildOauthSession,
) -> Result<GrokBuildOauthStatus, String> {
    let status = make_status(Some(&session));
    if !state
        .grok_build_oauth_state()
        .commit(operation, session, |s| {
            save_session_to_storage(app_handle, s)
        })?
    {
        return Err(format!("{LABEL} 登录已被更新的操作取代，请重试。"));
    }
    Ok(status)
}

pub fn should_prewarm_runtime_session(
    provider: &str,
    config: &LlmProviderConfig,
    session: Option<&GrokBuildOauthSession>,
) -> bool {
    provider == XAI_PROVIDER
        && session.is_some_and(|s| {
            effective_xai_auth_mode(config.xai_auth_mode, true) == XaiAuthMode::Oauth
                && (is_expiring(s.expires_at_ms) || s.access_token.trim().is_empty())
        })
}

async fn refresh_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    rejected: Option<&str>,
) -> Result<Option<GrokBuildOauthSession>, String> {
    let _guard = state.grok_build_oauth_state().lock_refresh().await;
    let Some((operation, session)) = state.grok_build_oauth_state().snapshot_for_refresh() else {
        return Ok(None);
    };
    let has_material = !session.access_token.trim().is_empty();
    if let Some(old) = rejected {
        if has_material && session.access_token != old {
            let old_sub = decode_jwt_claims::<JwtClaims>(old).and_then(|c| c.sub);
            if old_sub.is_none() || old_sub != session.account_id {
                return Err("Grok 账户已切换，请重试当前操作。".into());
            }
            return Ok(Some(session));
        }
    } else if !is_expiring(session.expires_at_ms) && has_material {
        return Ok(Some(session));
    }
    if session.refresh_token.trim().is_empty() {
        return Err(format!("{LABEL} 会话缺少 refresh token，请重新登录。"));
    }
    let token_response = match refresh_tokens_at(
        &state.http_client,
        TOKEN_URL,
        &session.refresh_token,
        TOKEN_HTTP_TIMEOUT,
    )
    .await
    {
        Ok(tokens) => tokens,
        Err(err) if err.invalidate_session => {
            match state
                .grok_build_oauth_state()
                .invalidate(Some(operation), || clear_session_from_storage(app_handle))
            {
                Ok(false) => return Err(err.message),
                Ok(true) => return Err("Grok Build 登录已失效，请重新登录。".to_string()),
                Err(clear_err) => return Err(format!("{}; {clear_err}", err.message)),
            }
        }
        Err(err) => return Err(err.message),
    };
    let refreshed = session_from_token_response(token_response, Some(&session))?;
    if !state
        .grok_build_oauth_state()
        .commit(operation, refreshed.clone(), |s| {
            save_session_to_storage(app_handle, s)
        })?
    {
        return Err(format!("{LABEL} 会话已被更新的操作取代，请重试。"));
    }
    Ok(Some(refreshed))
}

pub async fn recover_rejected_auth(
    app: &tauri::AppHandle,
    state: &AppState,
    rejected: &str,
) -> Result<String, String> {
    let token = decode_grok_build_oauth_access_token(rejected).ok_or("Grok 登录信息无效")?;
    let session = refresh_session(app, state, Some(&token))
        .await?
        .ok_or("Grok 登录正在更新，请重试。")?;
    encode_grok_build_oauth_access_token(&session.access_token)
        .ok_or_else(|| "Grok 登录缺少 token，请重新登录。".into())
}

pub fn sync_runtime_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
) -> Option<GrokBuildOauthSession> {
    oauth::sync_runtime_session(
        state.grok_build_oauth_state(),
        load_session_from_storage(app_handle),
        LABEL,
    )
}

pub fn status(state: &AppState) -> GrokBuildOauthStatus {
    make_status(state.read_grok_build_oauth_session().as_ref())
}

pub async fn prewarm_runtime_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
) -> Result<(), String> {
    if should_prewarm_runtime_session(
        &state.active_llm_provider(),
        &state.llm_provider_config(),
        state.read_grok_build_oauth_session().as_ref(),
    ) {
        refresh_session(app_handle, state, None).await?;
    }
    Ok(())
}

pub async fn login(
    app_handle: &tauri::AppHandle,
    state: &AppState,
) -> Result<GrokBuildOauthStatus, String> {
    let login = state
        .grok_build_oauth_state()
        .begin_login_after_refresh()
        .await;
    let operation = login.token();
    let listener = TcpListener::bind((CALLBACK_HOST, CALLBACK_PORT)).await.map_err(|e| {
        format!("无法占用 {LABEL} 回调端口 {CALLBACK_PORT}，请关闭占用该端口的程序或改用设备码登录: {e}")
    })?;
    let (verifier, challenge) = generate_pkce_pair();
    let state_token = generate_state();
    let auth_url = reqwest::Url::parse_with_params(
        AUTHORIZE_URL,
        &[
            ("response_type", "code"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", REDIRECT_URI),
            ("scope", SCOPE),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state_token),
        ],
    )
    .map_err(|e| format!("构造 {LABEL} 地址失败: {e}"))?
    .to_string();
    webbrowser::open(&auth_url).map_err(|e| format!("打开浏览器失败: {e}"))?;
    let OAuthCallback {
        code, mut stream, ..
    } = wait_for_callback(listener, state_token).await?;
    let result = async {
        let tokens: TokenResponse = post_form_json(
            &state.http_client,
            TOKEN_URL,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", REDIRECT_URI),
                ("client_id", CLIENT_ID),
                ("code_verifier", &verifier),
            ],
            "OAuth 授权码换 token 失败",
            "解析 OAuth token 响应失败",
            true,
        )
        .await?;
        let session = session_from_token_response(tokens, None)?;
        persist_login_session(app_handle, state, operation, session)
    }
    .await;
    drop(login);
    let html = match &result {
        Ok(_) => callback_html(
            "Authorization Successful",
            "可以关闭这个页面并返回轻语。",
            true,
        ),
        Err(e) => callback_html("Authorization Failed", e, false),
    };
    let _ = respond_with_html(&mut stream, "200 OK", &html).await;
    result
}

pub async fn start_device_code_login(
    state: &AppState,
) -> Result<GrokBuildOauthDeviceCodeChallenge, String> {
    oauth::start_device_code_challenge(
        state.grok_build_oauth_state(),
        "Grok Build",
        request_device_code(&state.http_client),
        |c| {
            (!c.device_code.trim().is_empty() && !c.user_code.trim().is_empty())
                .then(|| (device_challenge_binding(c), c.verification_url.as_str()))
        },
    )
    .await
}

pub async fn complete_device_code_login(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    challenge: GrokBuildOauthDeviceCodeChallenge,
) -> Result<GrokBuildOauthStatus, String> {
    let login = oauth::claim_device_code_challenge(
        state.grok_build_oauth_state(),
        "Grok Build",
        (!challenge.device_code.trim().is_empty() && !challenge.user_code.trim().is_empty())
            .then(|| device_challenge_binding(&challenge)),
    )?;
    let tokens = poll_device_code_token(&state.http_client, &challenge).await?;
    let session = session_from_token_response(tokens, None)?;
    let result = persist_login_session(app_handle, state, login.token(), session);
    drop(login);
    result
}

pub fn logout(app_handle: &tauri::AppHandle, state: &AppState) -> Result<(), String> {
    state
        .grok_build_oauth_state()
        .invalidate(None, || clear_session_from_storage(app_handle))
        .map(|_| ())
}

pub fn grok_cli_request_headers(access_token: &str) -> Result<reqwest::header::HeaderMap, String> {
    use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION};
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {access_token}"))
            .map_err(|e| format!("Grok Build token 包含非法字符: {e}"))?,
    );
    for (k, v) in [
        ("user-agent", GROK_CLI_USER_AGENT),
        ("x-grok-client-identifier", GROK_CLI_CLIENT_IDENTIFIER),
        ("X-XAI-Token-Auth", GROK_CLI_TOKEN_AUTH),
        ("x-grok-client-version", GROK_CLI_CLIENT_VERSION),
        ("content-type", "application/json"),
    ] {
        headers.insert(
            HeaderName::from_bytes(k.as_bytes()).expect("valid header name"),
            HeaderValue::from_static(v),
        );
    }
    Ok(headers)
}

pub async fn resolve_oauth_origin_api_key(
    app_handle: &tauri::AppHandle,
    state: &AppState,
) -> Result<String, String> {
    if state.read_grok_build_oauth_session().is_none() {
        return Ok(String::new());
    }
    Ok(refresh_session(app_handle, state, None)
        .await?
        .and_then(|s| encode_grok_build_oauth_access_token(&s.access_token))
        .unwrap_or_default())
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[tokio::test]
    async fn refresh_deadline_releases_login_waiter_for_stalled_headers_and_body() {
        use tokio::io::AsyncReadExt;
        for send_headers in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = [0u8; 2048];
                assert!(socket.read(&mut buffer).await.unwrap() > 0);
                if send_headers {
                    socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 256\r\n\r\n{").await.unwrap();
                }
                std::future::pending::<()>().await;
            });
            let coordinator = crate::state::oauth_session::OAuthSessionState::default();
            coordinator.restore(Some("original-refresh-token".to_string()));
            let guard = coordinator.lock_refresh().await;
            let client = reqwest::Client::new();
            let outcome = tokio::time::timeout(Duration::from_secs(1), async {
                tokio::join!(
                    async {
                        let result = refresh_tokens_at(
                            &client,
                            &endpoint,
                            "test-refresh",
                            Duration::from_millis(50),
                        )
                        .await;
                        drop(guard);
                        result
                    },
                    coordinator.begin_login_after_refresh()
                )
            })
            .await;
            server.abort();
            let (result, login) = outcome.expect("refresh deadline must release the login waiter");
            let error = result.unwrap_err();
            assert!(
                !error.invalidate_session,
                "network timeout must preserve credentials"
            );
            drop(login);
            assert_eq!(
                coordinator.read().as_deref(),
                Some("original-refresh-token")
            );
        }
    }

    #[tokio::test]
    async fn callback_total_deadline_includes_a_stalled_request_line() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();

        let mut stalled = tokio::net::TcpStream::connect(address).await.unwrap();
        stalled.write_all(b"GET /unfinished").await.unwrap();
        let result = tokio::time::timeout(
            Duration::from_millis(600),
            wait_for_callback_with_timeout(listener, "expected".into(), Duration::from_millis(200)),
        )
        .await;
        let Err(error) = result.expect("whole callback deadline must include accepted connections")
        else {
            panic!("partial line must not authorize login");
        };
        assert!(error.contains("回调超时"), "{error}");
    }

    #[tokio::test]
    async fn callback_ignores_unrelated_and_incomplete_requests() {
        use tokio::net::TcpStream;
        for request in [
            "GET /favicon.ico HTTP/1.1\r\n".to_string(),
            "GET /callback?state=wrong&code=bad HTTP/1.1\r\n".to_string(),
            "G".repeat(9_000),
            "GET /unfinished".to_string(),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let callback = tokio::spawn(wait_for_callback(listener, "expected".into()));
            let mut unrelated = TcpStream::connect(address).await.unwrap();
            unrelated.write_all(request.as_bytes()).await.unwrap();
            let mut valid = TcpStream::connect(address).await.unwrap();
            let _ = valid
                .write_all(b"GET /callback?state=expected&code=good HTTP/1.1\r\n\r\n")
                .await;
            let result = tokio::time::timeout(Duration::from_secs(4), callback)
                .await
                .expect("unrelated connection must not block a valid callback")
                .unwrap();
            assert_eq!(result.map(|callback| callback.code).unwrap(), "good");
        }
    }

    #[test]
    fn device_challenge_binding_uses_server_device_id_and_user_code() {
        let challenge = GrokBuildOauthDeviceCodeChallenge {
            verification_url: "https://example.invalid".to_string(),
            user_code: "USER-CODE".to_string(),
            device_code: "device-code".to_string(),
            interval_secs: 5,
        };

        assert_eq!(
            device_challenge_binding(&challenge),
            "device-code\0USER-CODE"
        );
    }

    #[test]
    fn oauth_metadata_rejects_malformed_json_and_non_file_atomic_targets() {
        let root = std::env::temp_dir().join(format!(
            "light-whisper-grok-oauth-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&root).expect("temporary metadata directory");
        let metadata_path = root.join("session.json");
        assert!(read_session_meta_at(&metadata_path)
            .expect("missing metadata is distinguishable")
            .is_none());
        crate::utils::paths::atomic_write(&metadata_path, b"{malformed")
            .expect("malformed metadata");

        assert!(read_session_meta_at(&metadata_path).is_err());
        crate::utils::paths::atomic_write(&metadata_path, b"{}").expect("empty metadata");
        assert!(read_session_meta_at(&metadata_path).is_err());

        let target_directory = root.join("target-directory");
        std::fs::create_dir_all(&target_directory).expect("atomic target directory");
        let metadata = PersistedGrokBuildOauthSession::default();
        assert!(write_metadata_at(&target_directory, &metadata).is_err());

        std::fs::remove_dir_all(root).expect("temporary metadata cleanup");
    }
}
