use std::time::Duration;

use reqwest::StatusCode;
use serde_json::{json, Value};

use crate::services::llm_provider::{self, LlmEndpoint};
use crate::services::{codex_oauth_service, grok_build_oauth_service};
use crate::state::user_profile::{ApiFormat, LlmReasoningMode};

use super::protocol::{
    adapt_body_for_backend, cached_output_token_limit_unsupported, ensure_non_empty_llm_content,
    extract_api_error_message, extract_content, has_output_token_limit,
    looks_like_output_token_limit_unsupported_error, remember_output_token_limit_unsupported,
    responses_api_url, strip_output_token_limits, uses_codex_chatgpt_backend,
    uses_deepseek_v4_responses, uses_grok_build_oauth_backend, uses_responses_api,
    validate_response_completion,
};
use super::request::LlmRequestOptions;
use super::stream::{
    read_anthropic_sse_stream, read_openai_responses_sse_stream, read_sse_stream,
    stream_progress_timeout, stream_total_timeout,
};

const ANTHROPIC_COMPAT_MAX_TOKENS: u64 = 4096;
const RETRYABLE_429_DELAYS_MS: &[u64] = &[600, 1200];

fn is_parameter_rejection(status: StatusCode) -> bool {
    matches!(status.as_u16(), 400 | 422)
}

fn reasoning_controls_rejected(endpoint: &LlmEndpoint, status: StatusCode, message: &str) -> bool {
    if llm_provider::looks_like_reasoning_unsupported_error(message) {
        return true;
    }
    let n = message.to_ascii_lowercase();
    (llm_provider::is_openrouter_like_endpoint(endpoint)
        || llm_provider::is_trustedrouter_like_endpoint(endpoint))
        && is_parameter_rejection(status)
        && n.contains("reasoning")
        && ["cannot be disabled", "is mandatory", "is required"]
            .iter()
            .any(|p| n.contains(p))
}

fn should_reduce_anthropic_budget(
    endpoint: &LlmEndpoint,
    status: StatusCode,
    message: &str,
    body: &Value,
) -> bool {
    let n = message.to_ascii_lowercase();
    endpoint.api_format == ApiFormat::Anthropic
        && is_parameter_rejection(status)
        && body["max_tokens"]
            .as_u64()
            .is_some_and(|l| l > ANTHROPIC_COMPAT_MAX_TOKENS)
        && n.contains("max_tokens")
        && [
            "maximum",
            "at most",
            "less than or equal",
            "too large",
            "exceed",
            "<=",
        ]
        .iter()
        .any(|p| n.contains(p))
}

pub(crate) fn dynamic_timeout(
    base_secs: u64,
    text_len: usize,
    body: &Value,
    web_search: bool,
) -> Duration {
    let total = base_secs
        .saturating_add((text_len / 200) as u64)
        .saturating_add((estimate_image_context_len(body) / (512 * 1024)) as u64 * 10)
        .saturating_add(if web_search { 45 } else { 0 });
    Duration::from_secs(total.min(base_secs.max(240)))
}

fn estimate_image_context_len(value: &Value) -> usize {
    fn visit(key: Option<&str>, value: &Value) -> usize {
        match value {
            Value::String(s) => match key {
                Some("image_url" | "url") if s.starts_with("data:image/") => s.len(),
                Some("data") if s.len() > 1024 => s.len(),
                _ => 0,
            },
            Value::Array(items) => items.iter().map(|i| visit(None, i)).sum(),
            Value::Object(map) => map.iter().map(|(k, v)| visit(Some(k), v)).sum(),
            _ => 0,
        }
    }
    visit(None, value)
}

pub(crate) fn is_retryable_overload_error(status: StatusCode, message: &str) -> bool {
    if status != StatusCode::TOO_MANY_REQUESTS {
        return false;
    }
    let n = message.to_ascii_lowercase();
    !n.contains("subscription_sharing_usage_limit_exceeded")
        && !n.contains("insufficient_quota")
        && [
            "queue_exceeded",
            "high traffic",
            "too many requests",
            "rate limit",
        ]
        .iter()
        .any(|p| n.contains(p))
}

pub(crate) fn request_url_for_backend<'a>(endpoint: &'a LlmEndpoint, api_key: &str) -> &'a str {
    if uses_codex_chatgpt_backend(endpoint, api_key) {
        codex_oauth_service::CHATGPT_CODEX_RESPONSES_URL
    } else if uses_grok_build_oauth_backend(endpoint, api_key) {
        grok_build_oauth_service::GROK_BUILD_RESPONSES_URL
    } else {
        endpoint.api_url.as_str()
    }
}

async fn read_error_body(
    response: reqwest::Response,
    deadline: tokio::time::Instant,
) -> Result<String, String> {
    tokio::time::timeout_at(deadline, response.text())
        .await
        .map_err(|_| "响应读取超时".to_string())?
        .map_err(|e| format!("响应读取失败: {e}"))
}

async fn dispatch_request(
    http_client: &reqwest::Client,
    endpoint: &LlmEndpoint,
    api_key: &str,
    headers: reqwest::header::HeaderMap,
    body: &Value,
    deadline: tokio::time::Instant,
) -> Result<reqwest::Response, String> {
    let mut request = http_client
        .post(request_url_for_backend(endpoint, api_key))
        .headers(headers);
    if llm_provider::is_trustedrouter_like_endpoint(endpoint) {
        request = request.header("X-Title", "Light-Whisper");
    }
    tokio::time::timeout_at(deadline, request.json(body).send())
        .await
        .map_err(|_| "请求超时".to_string())?
        .map_err(|e| format!("请求失败: {e}"))
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_with_auth_recovery<F, Fut>(
    client: &reqwest::Client,
    endpoint: &LlmEndpoint,
    auth: &str,
    mut headers: reqwest::header::HeaderMap,
    body: &Value,
    deadline: tokio::time::Instant,
    session_id: Option<u64>,
    recover: F,
) -> Result<
    (
        reqwest::Response,
        Option<String>,
        reqwest::header::HeaderMap,
    ),
    String,
>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Option<String>, String>>,
{
    let mut response =
        dispatch_request(client, endpoint, auth, headers.clone(), body, deadline).await?;
    let replacement = if response.status() == StatusCode::UNAUTHORIZED {
        tokio::time::timeout_at(deadline, recover())
            .await
            .map_err(|_| "认证刷新超时")??
    } else {
        None
    };
    if let Some(auth) = replacement.as_deref() {
        headers = llm_provider::build_auth_headers(&endpoint.api_format, auth)?;
        if uses_codex_chatgpt_backend(endpoint, auth) {
            if let Some(id) = session_id {
                headers.insert(
                    "session_id",
                    id.to_string().parse().map_err(|_| "会话标识无效")?,
                );
            }
        }
        response =
            dispatch_request(client, endpoint, auth, headers.clone(), body, deadline).await?;
    }
    Ok((response, replacement, headers))
}

struct RetryCtx<'a> {
    http_client: &'a reqwest::Client,
    endpoint: &'a LlmEndpoint,
    api_key: &'a str,
    headers: &'a reqwest::header::HeaderMap,
    deadline: tokio::time::Instant,
    mode: LlmReasoningMode,
}

impl RetryCtx<'_> {
    async fn send(
        &self,
        body: &Value,
    ) -> Result<Result<reqwest::Response, (StatusCode, String)>, String> {
        let resp = dispatch_request(
            self.http_client,
            self.endpoint,
            self.api_key,
            self.headers.clone(),
            body,
            self.deadline,
        )
        .await?;
        if resp.status().is_success() {
            Ok(Ok(resp))
        } else {
            let status = resp.status();
            let text = read_error_body(resp, self.deadline).await?;
            Ok(Err((
                status,
                extract_api_error_message(self.endpoint, &text),
            )))
        }
    }

    async fn send_stripping_output_limit(
        &self,
        body: &mut Value,
        warn_label: &str,
    ) -> Result<(Result<reqwest::Response, (StatusCode, String)>, bool), String> {
        match self.send(body).await? {
            Ok(resp) => Ok((Ok(resp), false)),
            Err((_, err))
                if looks_like_output_token_limit_unsupported_error(&err)
                    && has_output_token_limit(body) =>
            {
                log::warn!(
                    "{warn_label}: provider={}, model={}, err={err}",
                    self.endpoint.provider,
                    self.endpoint.model
                );
                strip_output_token_limits(body);
                Ok((self.send(body).await?, true))
            }
            Err(err) => Ok((Err(err), false)),
        }
    }

    async fn retry_after_reasoning_rejection(
        &self,
        base_body: &Value,
        initial_status: StatusCode,
        mut error_message: String,
    ) -> Result<reqwest::Response, String> {
        let is_responses = uses_responses_api(self.endpoint);
        if llm_provider::cached_auto_reasoning_strategy(self.endpoint, is_responses, self.mode)
            == Some(llm_provider::AutoReasoningStrategy::NoControls)
        {
            return Err(format!("API 返回错误 {initial_status}: {error_message}"));
        }

        let mut output_limit_unsupported = false;
        for (strategy, mut fallback_body) in llm_provider::auto_reasoning_fallback_bodies(
            self.endpoint,
            is_responses,
            base_body,
            self.mode,
        ) {
            log::warn!(
                "当前模型拒绝推理参数，尝试自动探测策略 {}: provider={}, model={}, err={}",
                strategy.strategy_name(),
                self.endpoint.provider,
                self.endpoint.model,
                error_message
            );
            let (outcome, stripped) = self
                .send_stripping_output_limit(
                    &mut fallback_body,
                    "当前后端不支持输出长度参数，已移除后继续推理参数探测",
                )
                .await?;
            output_limit_unsupported |= stripped;
            match outcome {
                Ok(resp) => {
                    if stripped {
                        remember_output_token_limit_unsupported(self.endpoint);
                    }
                    llm_provider::remember_auto_reasoning_strategy(
                        self.endpoint,
                        is_responses,
                        self.mode,
                        strategy,
                    );
                    return Ok(resp);
                }
                Err((status, err)) => {
                    error_message = err;
                    if !llm_provider::looks_like_reasoning_unsupported_error(&error_message) {
                        return Err(format!("API 返回错误 {status}: {error_message}"));
                    }
                }
            }
        }

        log::warn!(
            "当前模型不支持推理参数，已移除后自动重试: provider={}, model={}, err={}",
            self.endpoint.provider,
            self.endpoint.model,
            error_message
        );
        let mut fallback_body = base_body.clone();
        llm_provider::strip_reasoning_controls(&mut fallback_body);
        if output_limit_unsupported {
            strip_output_token_limits(&mut fallback_body);
        }
        let (outcome, stripped) = self
            .send_stripping_output_limit(
                &mut fallback_body,
                "当前后端不支持输出长度参数，已移除后继续无推理参数重试",
            )
            .await?;
        let resp = outcome.map_err(|(status, err)| format!("API 返回错误 {status}: {err}"))?;
        if output_limit_unsupported || stripped {
            remember_output_token_limit_unsupported(self.endpoint);
        }
        if llm_provider::is_auto_reasoning_endpoint(self.endpoint, is_responses) {
            llm_provider::remember_auto_reasoning_strategy(
                self.endpoint,
                is_responses,
                self.mode,
                llm_provider::AutoReasoningStrategy::NoControls,
            );
        }
        Ok(resp)
    }
}

pub async fn send_llm_request(
    http_client: &reqwest::Client,
    endpoint: &LlmEndpoint,
    api_key: &str,
    body: &Value,
    text_len: usize,
    app_handle: Option<&tauri::AppHandle>,
    options: LlmRequestOptions<'_>,
) -> Result<String, String> {
    let deepseek_ep = uses_deepseek_v4_responses(endpoint).then(|| LlmEndpoint {
        provider: endpoint.provider.clone(),
        api_url: responses_api_url(&endpoint.api_url),
        model: endpoint.model.clone(),
        timeout_secs: endpoint.timeout_secs,
        api_format: endpoint.api_format.clone(),
    });
    let endpoint = deepseek_ep.as_ref().unwrap_or(endpoint);
    let mut headers = llm_provider::build_auth_headers(&endpoint.api_format, api_key)
        .map_err(|e| format!("构建请求头失败: {e}"))?;
    if uses_grok_build_oauth_backend(endpoint, api_key) {
        if let Some(token) = grok_build_oauth_service::decode_grok_build_oauth_access_token(api_key)
        {
            headers = grok_build_oauth_service::grok_cli_request_headers(&token)
                .map_err(|e| format!("构建 Grok Build 请求头失败: {e}"))?;
        }
    }
    if uses_codex_chatgpt_backend(endpoint, api_key) {
        if let Some(id) = options.session_id {
            if let Ok(value) = id.to_string().parse() {
                headers.insert("session_id", value);
            }
        }
    }
    let mut request_body =
        adapt_body_for_backend(endpoint, api_key, body, options.openai_fast_mode);
    if cached_output_token_limit_unsupported(endpoint) {
        if endpoint.api_format == ApiFormat::Anthropic {
            if request_body["max_tokens"]
                .as_u64()
                .is_some_and(|l| l > ANTHROPIC_COMPAT_MAX_TOKENS)
            {
                request_body["max_tokens"] = json!(ANTHROPIC_COMPAT_MAX_TOKENS);
            }
        } else {
            strip_output_token_limits(&mut request_body);
        }
    }
    let deadline = tokio::time::Instant::now()
        + dynamic_timeout(
            endpoint.timeout_secs,
            text_len,
            &request_body,
            options.web_search,
        );
    let transport_stream = request_body
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let requested_stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
    let mut remember_initial_auto_reasoning = true;

    let (mut response, recovered_auth, request_headers) = dispatch_with_auth_recovery(
        http_client,
        endpoint,
        api_key,
        headers,
        &request_body,
        deadline,
        options.session_id,
        || async {
            match options.auth_context {
                Some((app, state)) => {
                    codex_oauth_service::recover_rejected_auth(
                        app,
                        state,
                        &endpoint.provider,
                        api_key,
                    )
                    .await
                }
                None => Ok(None),
            }
        },
    )
    .await?;
    headers = request_headers;
    let api_key = recovered_auth.as_deref().unwrap_or(api_key);

    if !response.status().is_success() {
        let mut status = response.status();
        let mut error_message =
            extract_api_error_message(endpoint, &read_error_body(response, deadline).await?);
        let ctx = RetryCtx {
            http_client,
            endpoint,
            api_key,
            headers: &headers,
            deadline,
            mode: options.reasoning_mode,
        };
        let mut successful_retry = None;
        if is_retryable_overload_error(status, &error_message) {
            for delay_ms in RETRYABLE_429_DELAYS_MS {
                log::warn!(
                    "LLM 请求遇到可重试的 429，延迟 {delay_ms}ms 后重试: provider={}, model={}, err={error_message}",
                    endpoint.provider,
                    endpoint.model
                );
                tokio::time::timeout_at(
                    deadline,
                    tokio::time::sleep(Duration::from_millis(*delay_ms)),
                )
                .await
                .map_err(|_| "请求超时".to_string())?;
                match ctx.send(&request_body).await? {
                    Ok(resp) => {
                        successful_retry = Some(resp);
                        break;
                    }
                    Err((s, err)) => {
                        status = s;
                        error_message = err;
                        if !is_retryable_overload_error(status, &error_message) {
                            break;
                        }
                    }
                }
            }
        }
        response = if let Some(resp) = successful_retry {
            resp
        } else if should_reduce_anthropic_budget(endpoint, status, &error_message, &request_body) {
            log::warn!(
                "当前模型拒绝较大的输出额度，使用兼容额度重试: provider={}, model={}",
                endpoint.provider,
                endpoint.model
            );
            let mut fallback = request_body.clone();
            fallback["max_tokens"] = json!(ANTHROPIC_COMPAT_MAX_TOKENS);
            let resp = ctx
                .send(&fallback)
                .await?
                .map_err(|(s, err)| format!("API 返回错误 {s}: {err}"))?;
            remember_output_token_limit_unsupported(endpoint);
            resp
        } else if looks_like_output_token_limit_unsupported_error(&error_message)
            && endpoint.api_format != ApiFormat::Anthropic
            && has_output_token_limit(&request_body)
        {
            log::warn!(
                "当前后端不支持输出长度参数，已移除后自动重试: provider={}, model={}, err={error_message}",
                endpoint.provider,
                endpoint.model
            );
            let mut fallback = request_body.clone();
            strip_output_token_limits(&mut fallback);
            let resp = match ctx.send(&fallback).await? {
                Ok(resp) => resp,
                Err((s, err))
                    if options.reasoning_mode != LlmReasoningMode::ProviderDefault
                        && reasoning_controls_rejected(endpoint, s, &err) =>
                {
                    remember_initial_auto_reasoning = false;
                    ctx.retry_after_reasoning_rejection(&fallback, s, err)
                        .await?
                }
                Err((s, err)) => return Err(format!("API 返回错误 {s}: {err}")),
            };
            remember_output_token_limit_unsupported(endpoint);
            resp
        } else if options.reasoning_mode != LlmReasoningMode::ProviderDefault
            && reasoning_controls_rejected(endpoint, status, &error_message)
        {
            remember_initial_auto_reasoning = false;
            ctx.retry_after_reasoning_rejection(&request_body, status, error_message)
                .await?
        } else {
            return Err(format!("API 返回错误 {status}: {error_message}"));
        };
    }

    if remember_initial_auto_reasoning
        && options.reasoning_mode != LlmReasoningMode::ProviderDefault
    {
        let is_responses = uses_responses_api(endpoint);
        if llm_provider::is_auto_reasoning_endpoint(endpoint, is_responses) {
            if let Some(strategy) = llm_provider::applied_auto_reasoning_strategy(&request_body) {
                llm_provider::remember_auto_reasoning_strategy(
                    endpoint,
                    is_responses,
                    options.reasoning_mode,
                    strategy,
                );
            }
        }
    }

    if !transport_stream {
        let json: Value = tokio::time::timeout_at(deadline, response.json())
            .await
            .map_err(|_| "响应读取超时".to_string())?
            .map_err(|e| format!("响应解析失败: {e}"))?;
        validate_response_completion(&json)?;
        return ensure_non_empty_llm_content(
            extract_content(endpoint, &json).unwrap_or_default(),
            endpoint,
            "non_stream",
        );
    }

    if requested_stream && app_handle.is_none() {
        return Err("流式请求缺少 app_handle".to_string());
    }
    let stream_app = requested_stream.then_some(app_handle).flatten();
    let progress_timeout = stream_progress_timeout(options);
    let total_timeout = stream_total_timeout(options);
    match endpoint.api_format {
        ApiFormat::Anthropic => {
            read_anthropic_sse_stream(
                endpoint,
                response,
                stream_app,
                options.stream_event,
                options.session_id,
                progress_timeout,
                total_timeout,
            )
            .await
        }
        ApiFormat::OpenaiCompat if uses_responses_api(endpoint) => {
            read_openai_responses_sse_stream(
                response,
                endpoint,
                stream_app,
                options.stream_event,
                options.session_id,
                progress_timeout,
                total_timeout,
                codex_oauth_service::is_chatgpt_plan_auth(api_key),
            )
            .await
        }
        ApiFormat::OpenaiCompat => {
            read_sse_stream(
                endpoint,
                response,
                stream_app,
                options.stream_event,
                options.session_id,
                progress_timeout,
                total_timeout,
            )
            .await
        }
    }
}

#[cfg(test)]
mod auth_recovery_tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn plan_auth(token: &str) -> String {
        use base64::Engine;
        format!(
            "openai-chatgpt-plan:{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
                serde_json::json!({"access_token":token,"account_id":"oaiapp_test"}).to_string()
            )
        )
    }

    #[tokio::test]
    async fn http_auth_recovery_retries_once_with_new_credentials_and_same_body() {
        for (first, second, count) in [(401, 200, 2), (401, 401, 2), (403, 200, 1), (402, 200, 1)] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = LlmEndpoint {
                provider: "openai".into(),
                api_url: format!("http://{}/responses", listener.local_addr().unwrap()),
                model: "test".into(),
                timeout_secs: 5,
                api_format: ApiFormat::OpenaiCompat,
            };
            let server = tokio::spawn(async move {
                let mut bodies = Vec::new();
                for i in 0..count {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut request = Vec::new();
                    loop {
                        let mut buffer = [0; 1024];
                        let n = socket.read(&mut buffer).await.unwrap();
                        assert!(n > 0);
                        request.extend_from_slice(&buffer[..n]);
                        if let Some(offset) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                            let headers =
                                String::from_utf8_lossy(&request[..offset]).to_ascii_lowercase();
                            let length: usize = headers
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length: "))
                                .unwrap()
                                .parse()
                                .unwrap();
                            if request.len() >= offset + 4 + length {
                                assert!(headers.contains(if i == 0 {
                                    "authorization: bearer stale"
                                } else {
                                    "authorization: bearer fresh"
                                }));
                                bodies.push(request[offset + 4..].to_vec());
                                break;
                            }
                        }
                    }
                    let status = if i == 0 { first } else { second };
                    socket.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").as_bytes()).await.unwrap();
                }
                if bodies.len() == 2 {
                    assert_eq!(bodies[0], bodies[1]);
                }
            });
            let callbacks = Arc::new(AtomicUsize::new(0));
            let callback_count = callbacks.clone();
            let auth = plan_auth("stale");
            let headers =
                llm_provider::build_auth_headers(&ApiFormat::OpenaiCompat, &auth).unwrap();
            let (response, replacement, _) = dispatch_with_auth_recovery(
                &reqwest::Client::new(),
                &endpoint,
                &auth,
                headers,
                &serde_json::json!({"input":[{"role":"user","content":"same request"}]}),
                tokio::time::Instant::now() + Duration::from_secs(3),
                None,
                || async move {
                    callback_count.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(plan_auth("fresh")))
                },
            )
            .await
            .unwrap();
            assert_eq!(
                response.status().as_u16(),
                if count == 2 { second } else { first }
            );
            assert_eq!(callbacks.load(Ordering::SeqCst), usize::from(first == 401));
            assert_eq!(replacement.is_some(), first == 401);
            server.await.unwrap();
        }
    }
}

#[cfg(test)]
mod app_title_tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn sent_headers(provider: &str) -> Vec<String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = LlmEndpoint {
            provider: provider.into(),
            api_url: format!(
                "http://{}/v1/chat/completions",
                listener.local_addr().unwrap()
            ),
            model: "test".into(),
            timeout_secs: 5,
            api_format: ApiFormat::OpenaiCompat,
        };
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut headers = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
                headers.push(line.trim_end().to_ascii_lowercase());
            }
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .await
                .unwrap();
            headers
        });
        let headers =
            llm_provider::build_auth_headers(&ApiFormat::OpenaiCompat, "test-key").unwrap();
        dispatch_request(
            &reqwest::Client::builder().no_proxy().build().unwrap(),
            &endpoint,
            "test-key",
            headers,
            &serde_json::json!({}),
            tokio::time::Instant::now() + Duration::from_secs(3),
        )
        .await
        .unwrap();
        server.await.unwrap()
    }

    #[tokio::test]
    async fn only_trustedrouter_requests_name_the_app() {
        let title = "x-title: light-whisper".to_string();
        let headers = sent_headers("trustedrouter").await;
        assert!(headers.contains(&title), "{headers:?}");
        assert!(headers.contains(&"authorization: bearer test-key".to_string()));
        for provider in ["openrouter", "my-gateway"] {
            let headers = sent_headers(provider).await;
            assert!(!headers.contains(&title), "{provider}: {headers:?}");
        }
    }
}
