use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};

#[cfg(test)]
use tokio::io::AsyncWriteExt;
#[cfg(test)]
use tokio::net::TcpListener;

use super::oauth_callback::{
    self as oauth, callback_html, decode_jwt_claims, decode_prefixed, deserialize_interval_secs,
    encode_prefixed, form_encode, generate_pkce_pair, generate_state, is_expiring,
    is_reauth_error_code, now_ms, oauth_error_code, post_form_json, respond_with_html,
    CallbackListeners, OAuthCallback, OAuthTokenResponse as TokenResponse, OAUTH_TIMEOUT_SECS,
    TOKEN_HTTP_TIMEOUT,
};
use crate::services::grok_build_oauth_service;
use crate::state::oauth_session::OAuthOperation;
use crate::state::user_profile::{LlmProviderConfig, OpenaiAuthMode, XaiAuthMode};
use crate::state::AppState;
use crate::utils::paths;

#[path = "chatgpt_sign_in.rs"]
mod chatgpt_sign_in;
pub use chatgpt_sign_in::{ChatgptAccount, ChatgptRegistration};

const OPENAI_PROVIDER: &str = "openai";
const XAI_PROVIDER: &str = "xai";
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const ISSUER: &str = "https://auth.openai.com";
pub const ORIGINATOR: &str = "codex_cli_rs";
pub const CHATGPT_BEARER_USER_AGENT: &str = "codex-cli";
pub const CHATGPT_CODEX_RESPONSES_URL: &str = "https://chatgpt.com/backend-api/codex/responses";
pub const CHATGPT_CODEX_MODELS_URL: &str = "https://chatgpt.com/backend-api/codex/models";
const DEFAULT_CALLBACK_PORT: u16 = 1455;
const CALLBACK_PATH: &str = "/auth/callback";
const SESSION_KEYRING_USER: &str = "openai-codex-oauth";
const SESSION_REFRESH_TOKEN_KEYRING_USER: &str = "openai-codex-oauth-refresh-token";
const LABEL: &str = "Codex OAuth";
const CHATGPT_BEARER_PREFIX: &str = "openai-codex-chatgpt:";
const CHATGPT_PLAN_PREFIX: &str = "openai-chatgpt-plan:";
const OAUTH_API_KEY_PREFIX: &str = "openai-codex-oauth-api-key:";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OpenaiCodexOauthSession {
    #[serde(default)]
    pub registration: Option<ChatgptRegistration>,
    pub id_token: String,
    pub access_token: String,
    pub refresh_token: String,
    pub api_key: String,
    pub expires_at_ms: Option<u64>,
    pub account_id: Option<String>,
    pub email: Option<String>,
    pub plan_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpenaiCodexOauthStatus {
    pub client_id: Option<String>,
    pub plan_usage_enabled: bool,
    pub saved_accounts: Vec<ChatgptAccount>,
    pub logged_in: bool,
    pub email: Option<String>,
    pub plan_type: Option<String>,
    pub account_id: Option<String>,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenaiCodexOauthDeviceCodeChallenge {
    pub verification_url: String,
    pub user_code: String,
    pub device_auth_id: String,
    pub interval_secs: u64,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_auth_id: String,
    #[serde(alias = "user_code", alias = "usercode")]
    user_code: String,
    #[serde(default, deserialize_with = "deserialize_interval_secs")]
    interval: u64,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeAuthorizationResponse {
    authorization_code: String,
    code_verifier: String,
}

#[derive(Debug, Deserialize, Default)]
struct JwtClaims {
    #[serde(default)]
    exp: Option<u64>,
    #[serde(default)]
    email: Option<String>,
    #[serde(rename = "https://api.openai.com/profile", default)]
    profile: Option<ProfileClaims>,
    #[serde(rename = "https://api.openai.com/auth", default)]
    auth: Option<AuthClaims>,
}

#[derive(Debug, Deserialize, Default)]
struct ProfileClaims {
    #[serde(default)]
    email: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct AuthClaims {
    #[serde(default)]
    chatgpt_account_id: Option<String>,
    #[serde(default)]
    chatgpt_plan_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatgptBearerToken {
    pub access_token: String,
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedOpenaiCodexOauthSession {
    #[serde(default)]
    registration: Option<ChatgptRegistration>,
    #[serde(default)]
    pub logged_out: bool,
    pub expires_at_ms: Option<u64>,
    pub account_id: Option<String>,
    pub email: Option<String>,
    pub plan_type: Option<String>,
}

pub struct ResolvedProviderAuth {
    pub api_key: String,
    pub chatgpt_token: Option<ChatgptBearerToken>,
}

impl ResolvedProviderAuth {
    fn api_key(api_key: String) -> Self {
        Self {
            api_key,
            chatgpt_token: None,
        }
    }
}

fn device_challenge_binding(challenge: &OpenaiCodexOauthDeviceCodeChallenge) -> String {
    format!("{}\0{}", challenge.device_auth_id, challenge.user_code)
}

fn make_status(session: Option<&OpenaiCodexOauthSession>) -> OpenaiCodexOauthStatus {
    let saved_accounts = chatgpt_sign_in::saved_accounts();
    match session {
        None => OpenaiCodexOauthStatus {
            saved_accounts,
            ..Default::default()
        },
        Some(s) => OpenaiCodexOauthStatus {
            client_id: s.registration.as_ref().map(|r| r.client_id.clone()),
            plan_usage_enabled: s
                .registration
                .as_ref()
                .is_none_or(|r| r.plan_usage_enabled()),
            saved_accounts,
            logged_in: true,
            email: s.email.clone(),
            plan_type: s.plan_type.clone(),
            account_id: s.account_id.clone(),
            expires_at_ms: s.expires_at_ms,
        },
    }
}

fn session_meta_path() -> PathBuf {
    paths::get_data_dir().join("openai_codex_oauth_session.json")
}

fn read_session_meta_at(path: &Path) -> Result<Option<PersistedOpenaiCodexOauthSession>, String> {
    oauth::read_session_meta_at(path, LABEL)
}

fn write_metadata_at(
    path: &Path,
    metadata: &PersistedOpenaiCodexOauthSession,
) -> Result<(), String> {
    oauth::write_metadata_at(path, metadata, LABEL)
}

fn write_logout_tombstone() -> Result<(), String> {
    write_metadata_at(
        &session_meta_path(),
        &PersistedOpenaiCodexOauthSession {
            logged_out: true,
            ..Default::default()
        },
    )
}

fn load_session_from_storage(app_handle: &tauri::AppHandle) -> Option<OpenaiCodexOauthSession> {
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
        return Some(OpenaiCodexOauthSession {
            registration: meta.registration.clone(),
            refresh_token,
            expires_at_ms: meta.expires_at_ms,
            account_id: meta.account_id.clone(),
            email: meta.email.clone(),
            plan_type: meta.plan_type.clone(),
            ..Default::default()
        });
    }
    oauth::load_legacy_session::<OpenaiCodexOauthSession>(app_handle, SESSION_KEYRING_USER).filter(
        |s| {
            !s.id_token.trim().is_empty()
                && !s.access_token.trim().is_empty()
                && !s.refresh_token.trim().is_empty()
        },
    )
}

fn write_session_meta(s: &OpenaiCodexOauthSession) -> Result<(), String> {
    write_metadata_at(
        &session_meta_path(),
        &PersistedOpenaiCodexOauthSession {
            registration: s.registration.clone(),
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
    s: &OpenaiCodexOauthSession,
) -> Result<(), String> {
    write_logout_tombstone()?;
    oauth::set_keyring_password(
        app_handle,
        SESSION_REFRESH_TOKEN_KEYRING_USER,
        &s.refresh_token,
        LABEL,
    )?;
    oauth::delete_keyring_password(
        app_handle,
        SESSION_KEYRING_USER,
        &format!("删除 {LABEL} legacy 会话"),
    )?;
    if let Some(registration) = &s.registration {
        chatgpt_sign_in::remember_account(registration)?;
    }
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

fn enrich_session_from_tokens(session: &mut OpenaiCodexOauthSession) {
    let claims = decode_jwt_claims::<JwtClaims>(&session.id_token)
        .or_else(|| decode_jwt_claims(&session.access_token));
    if let Some(c) = claims {
        session.email = c.email.or_else(|| c.profile.and_then(|p| p.email));
        if let Some(auth) = c.auth {
            session.account_id = auth
                .chatgpt_account_id
                .or_else(|| session.account_id.take());
            session.plan_type = auth.chatgpt_plan_type.or_else(|| session.plan_type.take());
        }
        if session.expires_at_ms.is_none() {
            session.expires_at_ms = c.exp.map(|e| e.saturating_mul(1000));
        }
    }
}

pub(crate) fn encode_chatgpt_bearer_token(token: &ChatgptBearerToken) -> Option<String> {
    let raw = serde_json::to_vec(token).ok()?;
    Some(format!(
        "{CHATGPT_BEARER_PREFIX}{}",
        oauth::base64_url_encode(&raw)
    ))
}

pub fn decode_chatgpt_bearer_token(input: &str) -> Option<ChatgptBearerToken> {
    let input = input.trim();
    let payload = input
        .strip_prefix(CHATGPT_BEARER_PREFIX)
        .or_else(|| input.strip_prefix(CHATGPT_PLAN_PREFIX))?;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    serde_json::from_slice(&raw).ok()
}

pub fn is_chatgpt_plan_auth(input: &str) -> bool {
    input.trim().starts_with(CHATGPT_PLAN_PREFIX) && decode_chatgpt_bearer_token(input).is_some()
}

pub fn encode_oauth_api_key(api_key: &str) -> Option<String> {
    encode_prefixed(OAUTH_API_KEY_PREFIX, api_key)
}

pub fn decode_oauth_api_key(input: &str) -> Option<String> {
    decode_prefixed(OAUTH_API_KEY_PREFIX, input)
}

pub fn is_oauth_origin_auth(input: &str) -> bool {
    decode_chatgpt_bearer_token(input).is_some() || decode_oauth_api_key(input).is_some()
}

fn auth_from_openai_session(
    session: OpenaiCodexOauthSession,
) -> Result<ResolvedProviderAuth, String> {
    let access_token = session.access_token.trim();
    let chatgpt_token = (!access_token.is_empty()).then(|| ChatgptBearerToken {
        access_token: access_token.to_string(),
        account_id: session
            .registration
            .as_ref()
            .map(|r| r.client_id.clone())
            .or(session.account_id),
    });
    let api_key = if let Some(registration) = &session.registration {
        if !registration.plan_usage_enabled() {
            return Err("ChatGPT 套餐使用未获授权，请重新登录并允许轻语使用套餐额度。".into());
        }
        let token = chatgpt_token
            .as_ref()
            .ok_or("ChatGPT 登录缺少 access token，请重新登录。")?;
        encode_chatgpt_bearer_token(token)
            .ok_or("编码 ChatGPT 会话失败")?
            .replacen(CHATGPT_BEARER_PREFIX, CHATGPT_PLAN_PREFIX, 1)
    } else if !session.api_key.trim().is_empty() {
        encode_oauth_api_key(&session.api_key)
            .ok_or_else(|| "包装 OpenAI OAuth API Key 失败".to_string())?
    } else if let Some(token) = &chatgpt_token {
        encode_chatgpt_bearer_token(token)
            .ok_or_else(|| "编码 OpenAI Codex bearer 会话失败".to_string())?
    } else {
        String::new()
    };
    Ok(ResolvedProviderAuth {
        api_key,
        chatgpt_token,
    })
}

fn oauth_error_message(error_code: &str, error_description: Option<&str>) -> String {
    if error_code == "access_denied"
        && error_description
            .unwrap_or_default()
            .to_ascii_lowercase()
            .contains("missing_codex_entitlement")
    {
        return "当前 ChatGPT 工作区没有 Codex 权限，请联系管理员开通。".to_string();
    }
    match error_description.filter(|v| !v.trim().is_empty()) {
        Some(desc) => format!("OpenAI Codex OAuth 登录失败: {desc}"),
        None => format!("OpenAI Codex OAuth 登录失败: {error_code}"),
    }
}

async fn bind_callback_listeners() -> Result<CallbackListeners, String> {
    CallbackListeners::bind_dual(DEFAULT_CALLBACK_PORT).await
}

async fn wait_for_callback(
    listeners: CallbackListeners,
    expected_state: String,
) -> Result<OAuthCallback, String> {
    wait_for_callback_with_timeout(
        listeners,
        expected_state,
        Duration::from_secs(OAUTH_TIMEOUT_SECS),
    )
    .await
}

async fn wait_for_callback_with_timeout(
    listeners: CallbackListeners,
    expected_state: String,
    timeout: Duration,
) -> Result<OAuthCallback, String> {
    oauth::wait_for_callback_with_timeout(
        listeners,
        CALLBACK_PATH,
        expected_state,
        timeout,
        "OpenAI OAuth",
        oauth_error_message,
    )
    .await
}

async fn exchange_code_for_tokens(
    client: &reqwest::Client,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> Result<TokenResponse, String> {
    post_form_json(
        client,
        &format!("{ISSUER}/oauth/token"),
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("client_id", CLIENT_ID),
            ("code_verifier", code_verifier),
        ],
        "OAuth 授权码换 token 失败",
        "解析 OAuth token 响应失败",
        false,
    )
    .await
}

async fn request_device_code(
    client: &reqwest::Client,
) -> Result<OpenaiCodexOauthDeviceCodeChallenge, String> {
    let response = client
        .post(format!("{ISSUER}/api/accounts/deviceauth/usercode"))
        .timeout(TOKEN_HTTP_TIMEOUT)
        .json(&serde_json::json!({ "client_id": CLIENT_ID }))
        .send()
        .await
        .map_err(|e| format!("请求 OpenAI Codex 设备码失败: {e}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(
                "当前 OpenAI Codex 登录服务未启用设备码登录，请使用浏览器登录。".to_string(),
            );
        }
        return Err(format!("请求 OpenAI Codex 设备码失败 {status}: {body}"));
    }
    let payload: DeviceCodeResponse = response
        .json()
        .await
        .map_err(|e| format!("解析 OpenAI Codex 设备码响应失败: {e}"))?;
    Ok(OpenaiCodexOauthDeviceCodeChallenge {
        verification_url: format!("{ISSUER}/codex/device"),
        user_code: payload.user_code,
        device_auth_id: payload.device_auth_id,
        interval_secs: payload.interval.max(1),
    })
}

async fn poll_device_code_authorization(
    client: &reqwest::Client,
    challenge: &OpenaiCodexOauthDeviceCodeChallenge,
) -> Result<DeviceCodeAuthorizationResponse, String> {
    let url = format!("{ISSUER}/api/accounts/deviceauth/token");
    let max_wait = Duration::from_secs(15 * 60);
    let interval = Duration::from_secs(challenge.interval_secs.clamp(1, 30));
    let start = Instant::now();
    loop {
        let response = client
            .post(&url)
            .timeout(TOKEN_HTTP_TIMEOUT)
            .json(&serde_json::json!({
                "device_auth_id": challenge.device_auth_id,
                "user_code": challenge.user_code,
            }))
            .send()
            .await
            .map_err(|e| format!("轮询 OpenAI Codex 设备码授权失败: {e}"))?;
        let status = response.status();
        if status.is_success() {
            let payload: DeviceCodeAuthorizationResponse = response
                .json()
                .await
                .map_err(|e| format!("解析 OpenAI Codex 设备码授权响应失败: {e}"))?;
            if payload.authorization_code.trim().is_empty()
                || payload.code_verifier.trim().is_empty()
            {
                return Err("OpenAI Codex 设备码授权响应缺少授权码，请重试。".to_string());
            }
            return Ok(payload);
        }
        if matches!(
            status,
            reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::NOT_FOUND
        ) {
            if start.elapsed() >= max_wait {
                return Err("OpenAI Codex 设备码登录超时，请重新开始登录。".to_string());
            }
            tokio::time::sleep(interval.min(max_wait.saturating_sub(start.elapsed()))).await;
            continue;
        }
        let body = response.text().await.unwrap_or_default();
        return Err(format!("OpenAI Codex 设备码授权失败 {status}: {body}"));
    }
}

async fn refresh_tokens_at(
    client: &reqwest::Client,
    endpoint: &str,
    refresh_token: &str,
    timeout: Duration,
) -> Result<TokenResponse, String> {
    let response = client
        .post(endpoint)
        .timeout(timeout)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_encode(
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("client_id", CLIENT_ID),
            ],
            "构造 OAuth 刷新参数失败",
        )?)
        .send()
        .await
        .map_err(|e| format!("刷新 {LABEL} token 失败: {e}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::UNAUTHORIZED
            || oauth_error_code(&body)
                .as_deref()
                .is_some_and(is_reauth_error_code)
        {
            return Err("CODEX_REAUTH_REQUIRED: Codex 登录已失效，请重新登录。".into());
        }
        return Err(format!("刷新 {LABEL} token 失败 ({status})，请稍后重试。"));
    }
    response
        .json()
        .await
        .map_err(|e| format!("解析刷新 token 响应失败: {e}"))
}

fn session_has_runtime_auth_material(session: &OpenaiCodexOauthSession) -> bool {
    !session.api_key.trim().is_empty() || !session.access_token.trim().is_empty()
}

fn session_from_token_response(token: TokenResponse) -> Result<OpenaiCodexOauthSession, String> {
    let id_token = token
        .id_token
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| "OAuth 响应缺少 id_token，无法继续。".to_string())?;
    let refresh_token = token
        .refresh_token
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| "OAuth 响应缺少 refresh_token，无法继续。".to_string())?;
    let mut session = OpenaiCodexOauthSession {
        id_token,
        access_token: token.access_token,
        refresh_token,
        expires_at_ms: token.expires_in.map(|e| now_ms().saturating_add(e * 1000)),
        ..Default::default()
    };
    enrich_session_from_tokens(&mut session);
    Ok(session)
}

fn persist_login_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    operation: OAuthOperation,
    session: OpenaiCodexOauthSession,
) -> Result<OpenaiCodexOauthStatus, String> {
    let mut status = make_status(Some(&session));
    if !state
        .openai_codex_oauth_state()
        .commit(operation, session, |s| {
            save_session_to_storage(app_handle, s)
        })?
    {
        return Err("OpenAI Codex OAuth 登录已被更新的操作取代，请重试。".to_string());
    }
    status.saved_accounts = chatgpt_sign_in::saved_accounts();
    Ok(status)
}

pub(crate) fn should_prewarm_runtime_session(
    provider: &str,
    config: &LlmProviderConfig,
    session: Option<&OpenaiCodexOauthSession>,
) -> bool {
    provider == OPENAI_PROVIDER
        && config.openai_auth_mode.unwrap_or(OpenaiAuthMode::Oauth) == OpenaiAuthMode::Oauth
        && session
            .is_some_and(|s| is_expiring(s.expires_at_ms) || !session_has_runtime_auth_material(s))
}

async fn refresh_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    rejected_auth: Option<&str>,
) -> Result<Option<OpenaiCodexOauthSession>, String> {
    let _guard = state.openai_codex_oauth_state().lock_refresh().await;
    let Some((operation, mut session)) = state.openai_codex_oauth_state().snapshot_for_refresh()
    else {
        return Ok(None);
    };
    let refresh_start = Instant::now();
    if let Some(rejected) = rejected_auth {
        let current = auth_from_openai_session(session.clone())?;
        if let (Some(old), Some(new)) = (
            decode_chatgpt_bearer_token(rejected),
            current.chatgpt_token.as_ref(),
        ) {
            if old.account_id != new.account_id
                || is_chatgpt_plan_auth(rejected) != session.registration.is_some()
            {
                return Err("ChatGPT 账户已切换，请重试当前操作。".into());
            }
        } else if current.api_key != rejected {
            return Err("ChatGPT 认证已更新，请重试当前操作。".into());
        }
        if session_has_runtime_auth_material(&session) && current.api_key != rejected {
            return Ok(Some(session));
        }
    } else if !is_expiring(session.expires_at_ms) && session_has_runtime_auth_material(&session) {
        return Ok(Some(session));
    }

    if session.registration.is_some() {
        let refreshed = match chatgpt_sign_in::refresh(&state.http_client, &session).await {
            Ok(s) => s,
            Err(e) => {
                if e.starts_with("CHATGPT_REAUTH_REQUIRED:") {
                    state
                        .openai_codex_oauth_state()
                        .invalidate(Some(operation), || clear_session_from_storage(app_handle))?;
                }
                return Err(e);
            }
        };
        if !state
            .openai_codex_oauth_state()
            .commit(operation, refreshed.clone(), |s| {
                save_session_to_storage(app_handle, s)
            })?
        {
            return Err("ChatGPT 会话已被更新的操作取代，请重试。".into());
        }
        return Ok(Some(refreshed));
    }

    let needs_rehydration =
        session.id_token.trim().is_empty() || session.access_token.trim().is_empty();
    let mut refreshed = if is_expiring(session.expires_at_ms)
        || needs_rehydration
        || rejected_auth.is_some()
    {
        if session.refresh_token.trim().is_empty() {
            return Err("OpenAI Codex OAuth 会话缺少 refresh token，请重新登录。".to_string());
        }
        let tokens = match refresh_tokens_at(
            &state.http_client,
            &format!("{ISSUER}/oauth/token"),
            &session.refresh_token,
            TOKEN_HTTP_TIMEOUT,
        )
        .await
        {
            Ok(t) => t,
            Err(e) => {
                if e.starts_with("CODEX_REAUTH_REQUIRED:") {
                    state
                        .openai_codex_oauth_state()
                        .invalidate(Some(operation), || clear_session_from_storage(app_handle))?;
                }
                return Err(e);
            }
        };
        OpenaiCodexOauthSession {
            id_token: tokens.id_token.unwrap_or_else(|| session.id_token.clone()),
            access_token: tokens.access_token,
            refresh_token: tokens
                .refresh_token
                .unwrap_or_else(|| session.refresh_token.clone()),
            expires_at_ms: tokens.expires_in.map(|e| now_ms().saturating_add(e * 1000)),
            account_id: session.account_id.take(),
            email: session.email.take(),
            plan_type: session.plan_type.take(),
            ..Default::default()
        }
    } else {
        session
    };
    enrich_session_from_tokens(&mut refreshed);
    if !state
        .openai_codex_oauth_state()
        .commit(operation, refreshed.clone(), |s| {
            save_session_to_storage(app_handle, s)
        })?
    {
        return Err("OpenAI Codex OAuth 会话已被更新的操作取代，请重试。".to_string());
    }
    log::info!(
        "OpenAI Codex OAuth refresh 完成 ({}ms)",
        refresh_start.elapsed().as_millis()
    );
    Ok(Some(refreshed))
}

pub fn sync_runtime_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
) -> Option<OpenaiCodexOauthSession> {
    oauth::sync_runtime_session(
        state.openai_codex_oauth_state(),
        load_session_from_storage(app_handle),
        "OpenAI Codex OAuth",
    )
}

pub fn status(state: &AppState) -> OpenaiCodexOauthStatus {
    make_status(state.read_openai_codex_oauth_session().as_ref())
}

pub async fn prewarm_runtime_session(
    app_handle: &tauri::AppHandle,
    state: &AppState,
) -> Result<(), String> {
    if should_prewarm_runtime_session(
        &state.active_llm_provider(),
        &state.llm_provider_config(),
        state.read_openai_codex_oauth_session().as_ref(),
    ) {
        refresh_session(app_handle, state, None).await?;
    }
    Ok(())
}

pub async fn login(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    client_id: Option<&str>,
    new_account: bool,
) -> Result<OpenaiCodexOauthStatus, String> {
    chatgpt_sign_in::login(app_handle, state, client_id, new_account).await
}

pub async fn start_device_code_login(
    state: &AppState,
) -> Result<OpenaiCodexOauthDeviceCodeChallenge, String> {
    oauth::start_device_code_challenge(
        state.openai_codex_oauth_state(),
        "OpenAI Codex",
        request_device_code(&state.http_client),
        |c| {
            (!c.device_auth_id.trim().is_empty() && !c.user_code.trim().is_empty())
                .then(|| (device_challenge_binding(c), c.verification_url.as_str()))
        },
    )
    .await
}

pub async fn complete_device_code_login(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    challenge: OpenaiCodexOauthDeviceCodeChallenge,
) -> Result<OpenaiCodexOauthStatus, String> {
    let login = oauth::claim_device_code_challenge(
        state.openai_codex_oauth_state(),
        "OpenAI Codex",
        (!challenge.device_auth_id.trim().is_empty() && !challenge.user_code.trim().is_empty())
            .then(|| device_challenge_binding(&challenge)),
    )?;
    let auth = poll_device_code_authorization(&state.http_client, &challenge).await?;
    let tokens = exchange_code_for_tokens(
        &state.http_client,
        &auth.authorization_code,
        &format!("{ISSUER}/deviceauth/callback"),
        &auth.code_verifier,
    )
    .await?;
    let session = session_from_token_response(tokens)?;
    let result = persist_login_session(app_handle, state, login.token(), session);
    drop(login);
    result
}

pub async fn logout(app_handle: &tauri::AppHandle, state: &AppState) -> Result<(), String> {
    let _guard = state.openai_codex_oauth_state().lock_refresh().await;
    let session = state.read_openai_codex_oauth_session();
    state
        .openai_codex_oauth_state()
        .invalidate(None, || clear_session_from_storage(app_handle))?;
    if let Some(session) = session.filter(|s| s.registration.is_some()) {
        chatgpt_sign_in::revoke(&state.http_client, &session).await?;
    }
    Ok(())
}

pub async fn remove_account(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    client_id: &str,
) -> Result<OpenaiCodexOauthStatus, String> {
    if client_id.trim().is_empty() {
        return Err("请选择要移除的 ChatGPT 账户。".into());
    }
    let _guard = state.openai_codex_oauth_state().lock_refresh().await;
    let removed = state.openai_codex_oauth_state().invalidate_matching(
        |s| {
            s.registration
                .as_ref()
                .is_some_and(|r| r.client_id == client_id)
        },
        |active| {
            if active {
                clear_session_from_storage(app_handle)?;
            }
            chatgpt_sign_in::forget_account(client_id)
        },
    )?;
    if let Some(session) = removed {
        chatgpt_sign_in::revoke(&state.http_client, &session).await?;
    }
    Ok(status(state))
}

pub async fn recover_rejected_auth(
    app: &tauri::AppHandle,
    state: &AppState,
    provider: &str,
    rejected: &str,
) -> Result<Option<String>, String> {
    if provider == XAI_PROVIDER
        && grok_build_oauth_service::is_grok_build_oauth_origin_auth(rejected)
    {
        return grok_build_oauth_service::recover_rejected_auth(app, state, rejected)
            .await
            .map(Some);
    }
    if provider != OPENAI_PROVIDER || !is_oauth_origin_auth(rejected) {
        return Ok(None);
    }
    let snapshot = state
        .read_openai_codex_oauth_session()
        .ok_or("ChatGPT 已退出登录，请重新登录。")?;
    let current = auth_from_openai_session(snapshot.clone())?;
    if let (Some(old), Some(new)) = (decode_chatgpt_bearer_token(rejected), current.chatgpt_token) {
        if old.account_id != new.account_id
            || is_chatgpt_plan_auth(rejected) != snapshot.registration.is_some()
        {
            return Err("ChatGPT 账户已切换，请重试当前操作。".into());
        }
    }
    let session = refresh_session(app, state, Some(rejected))
        .await?
        .ok_or("ChatGPT 登录正在更新，请重试。")?;
    let refreshed = auth_from_openai_session(session)?.api_key;
    if decode_oauth_api_key(rejected).is_some() != decode_oauth_api_key(&refreshed).is_some() {
        return Err("ChatGPT 认证路线已更新，请重新执行当前操作。".into());
    }
    Ok(Some(refreshed))
}

pub async fn resolve_api_key_for_provider_with_auth_mode(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    provider: &str,
    manual_api_key: &str,
    auth_mode_override: Option<OpenaiAuthMode>,
    xai_auth_mode_override: Option<XaiAuthMode>,
) -> Result<String, String> {
    resolve_provider_auth_with_auth_mode(
        app_handle,
        state,
        provider,
        manual_api_key,
        auth_mode_override,
        xai_auth_mode_override,
    )
    .await
    .map(|auth| auth.api_key)
}

pub async fn resolve_provider_auth_with_auth_mode(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    provider: &str,
    manual_api_key: &str,
    auth_mode: Option<OpenaiAuthMode>,
    xai_auth_mode: Option<XaiAuthMode>,
) -> Result<ResolvedProviderAuth, String> {
    let manual = manual_api_key.trim();
    if provider == XAI_PROVIDER {
        return match grok_build_oauth_service::effective_xai_auth_mode(
            xai_auth_mode,
            state.read_grok_build_oauth_session().is_some(),
        ) {
            XaiAuthMode::ApiKey => Ok(ResolvedProviderAuth::api_key(manual.to_string())),
            XaiAuthMode::Oauth => {
                grok_build_oauth_service::resolve_oauth_origin_api_key(app_handle, state)
                    .await
                    .map(ResolvedProviderAuth::api_key)
            }
        };
    }
    if provider != OPENAI_PROVIDER {
        return Ok(ResolvedProviderAuth::api_key(manual.to_string()));
    }
    let mode = auth_mode.unwrap_or(if state.read_openai_codex_oauth_session().is_some() {
        OpenaiAuthMode::Oauth
    } else {
        OpenaiAuthMode::ApiKey
    });
    match mode {
        OpenaiAuthMode::ApiKey => Ok(ResolvedProviderAuth::api_key(manual.to_string())),
        OpenaiAuthMode::Oauth => {
            if state.read_openai_codex_oauth_session().is_none() {
                return Ok(ResolvedProviderAuth::api_key(String::new()));
            }
            match refresh_session(app_handle, state, None).await? {
                Some(session) => auth_from_openai_session(session),
                None => Ok(ResolvedProviderAuth::api_key(String::new())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
                !error.starts_with("CODEX_REAUTH_REQUIRED:"),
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
    async fn browser_callback_uses_an_available_port_when_codex_is_running() {
        let occupied = TcpListener::bind(("127.0.0.1", DEFAULT_CALLBACK_PORT)).await;
        let listeners = bind_callback_listeners()
            .await
            .expect("busy preferred port must fall back");
        assert_ne!(listeners.port, DEFAULT_CALLBACK_PORT);
        drop(occupied);
    }

    #[tokio::test]
    async fn callback_total_deadline_includes_a_stalled_request_line() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let port = listener.local_addr().unwrap().port();
        let listeners = CallbackListeners {
            ipv4: listener,
            ipv6: None,
            port,
        };
        let mut stalled = tokio::net::TcpStream::connect(address).await.unwrap();
        stalled.write_all(b"GET /unfinished").await.unwrap();
        let result = tokio::time::timeout(
            Duration::from_millis(600),
            wait_for_callback_with_timeout(
                listeners,
                "expected".into(),
                Duration::from_millis(200),
            ),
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
            "GET /auth/callback?state=wrong&code=bad HTTP/1.1\r\n".to_string(),
            "G".repeat(9_000),
            "GET /unfinished".to_string(),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let port = listener.local_addr().unwrap().port();
            let listeners = CallbackListeners {
                ipv4: listener,
                ipv6: None,
                port,
            };
            let callback = tokio::spawn(wait_for_callback(listeners, "expected".into()));
            let mut unrelated = TcpStream::connect(address).await.unwrap();
            unrelated.write_all(request.as_bytes()).await.unwrap();
            let mut valid = TcpStream::connect(address).await.unwrap();
            let _ = valid
                .write_all(b"GET /auth/callback?state=expected&code=good HTTP/1.1\r\n\r\n")
                .await;
            let result = tokio::time::timeout(Duration::from_secs(4), callback)
                .await
                .expect("unrelated connection must not block a valid callback")
                .unwrap();
            assert_eq!(result.map(|callback| callback.code).unwrap(), "good");
        }
    }

    #[test]
    fn resolved_oauth_api_key_and_catalog_token_come_from_one_session() {
        let session = OpenaiCodexOauthSession {
            api_key: "derived-key-a".into(),
            access_token: "bearer-a".into(),
            account_id: Some("account-a".into()),
            ..Default::default()
        };
        let auth = auth_from_openai_session(session).unwrap();
        assert_eq!(
            decode_oauth_api_key(&auth.api_key).as_deref(),
            Some("derived-key-a")
        );
        let token = auth.chatgpt_token.unwrap();
        assert_eq!(token.access_token, "bearer-a");
        assert_eq!(token.account_id.as_deref(), Some("account-a"));
    }

    #[test]
    fn resolved_bearer_encoding_preserves_its_catalog_identity() {
        let auth = auth_from_openai_session(OpenaiCodexOauthSession {
            access_token: "bearer-only".into(),
            account_id: Some("bearer-account".into()),
            ..Default::default()
        })
        .unwrap();
        let encoded = decode_chatgpt_bearer_token(&auth.api_key).unwrap();
        let token = auth.chatgpt_token.unwrap();
        assert_eq!(encoded.access_token, token.access_token);
        assert_eq!(encoded.account_id, token.account_id);
    }

    #[test]
    fn device_code_response_accepts_string_interval_and_usercode_alias() {
        let payload = serde_json::json!({
            "device_auth_id": "device-auth",
            "usercode": "ABCD-1234",
            "interval": "7"
        });

        let parsed: DeviceCodeResponse =
            serde_json::from_value(payload).expect("device code response should parse");

        assert_eq!(parsed.device_auth_id, "device-auth");
        assert_eq!(parsed.user_code, "ABCD-1234");
        assert_eq!(parsed.interval, 7);
    }

    #[test]
    fn device_code_challenge_uses_camel_case_wire_shape() {
        let challenge = OpenaiCodexOauthDeviceCodeChallenge {
            verification_url: "https://auth.openai.com/codex/device".to_string(),
            user_code: "ABCD-1234".to_string(),
            device_auth_id: "device-auth".to_string(),
            interval_secs: 5,
        };

        let wire = serde_json::to_value(challenge).expect("challenge should serialize");

        assert_eq!(
            wire["verificationUrl"],
            "https://auth.openai.com/codex/device"
        );
        assert_eq!(wire["userCode"], "ABCD-1234");
        assert_eq!(wire["deviceAuthId"], "device-auth");
        assert_eq!(wire["intervalSecs"], 5);
    }

    #[test]
    fn device_challenge_binding_uses_server_device_id_and_user_code() {
        let challenge = OpenaiCodexOauthDeviceCodeChallenge {
            verification_url: "https://example.invalid".to_string(),
            user_code: "USER-CODE".to_string(),
            device_auth_id: "device-auth".to_string(),
            interval_secs: 5,
        };

        assert_eq!(
            device_challenge_binding(&challenge),
            "device-auth\0USER-CODE"
        );
    }

    #[test]
    fn callback_page_uses_the_native_ui_font_stack() {
        let html = callback_html("<Title>", "Message & details", false);

        assert!(html
            .contains("font-family:-apple-system,BlinkMacSystemFont,'SF Pro Text','PingFang SC'"));
        assert!(!html.contains("@font-face"));
        assert!(!html.contains("data:font/woff2;base64,"));
        assert!(html.contains("letter-spacing:-.008em"));
        assert!(html.contains("letter-spacing:-.02em"));
        assert!(html.contains("&lt;Title&gt;"));
        assert!(html.contains("Message &amp; details"));
    }

    #[test]
    fn oauth_metadata_rejects_malformed_json_and_non_file_atomic_targets() {
        let root = std::env::temp_dir().join(format!(
            "light-whisper-codex-oauth-{}-{}",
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
        let metadata = PersistedOpenaiCodexOauthSession::default();
        assert!(write_metadata_at(&target_directory, &metadata).is_err());

        std::fs::remove_dir_all(root).expect("temporary metadata cleanup");
    }
}
