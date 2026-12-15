use std::collections::HashSet;
use std::sync::OnceLock;

use serde_json::{json, Value};

use crate::services::llm_provider::{self, LlmEndpoint};
use crate::services::{codex_oauth_service, grok_build_oauth_service};
use crate::state::user_profile::ApiFormat;

static OUTPUT_TOKEN_LIMIT_UNSUPPORTED_CACHE: OnceLock<parking_lot::Mutex<HashSet<String>>> =
    OnceLock::new();
const OUTPUT_LIMIT_KEYS: &[&str] = &["max_output_tokens", "max_completion_tokens", "max_tokens"];

pub(crate) fn uses_codex_chatgpt_backend(endpoint: &LlmEndpoint, api_key: &str) -> bool {
    endpoint.provider == "openai"
        && !codex_oauth_service::is_chatgpt_plan_auth(api_key)
        && codex_oauth_service::decode_chatgpt_bearer_token(api_key).is_some()
}

pub(crate) fn uses_grok_build_oauth_backend(endpoint: &LlmEndpoint, api_key: &str) -> bool {
    endpoint.provider == "xai" && grok_build_oauth_service::is_grok_build_oauth_origin_auth(api_key)
}

pub(crate) fn uses_responses_api(endpoint: &LlmEndpoint) -> bool {
    llm_provider::endpoint_uses_responses_api(endpoint)
}

pub(crate) fn uses_deepseek_v4_responses(endpoint: &LlmEndpoint) -> bool {
    endpoint.api_format == ApiFormat::OpenaiCompat
        && endpoint.provider == "deepseek"
        && matches!(
            endpoint.model.as_str(),
            "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4-pro"
        )
}

pub(crate) fn request_uses_responses_api(endpoint: &LlmEndpoint) -> bool {
    uses_responses_api(endpoint) || uses_deepseek_v4_responses(endpoint)
}

pub(crate) fn responses_api_url(api_url: &str) -> String {
    let trimmed = api_url.trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with("/responses") {
        trimmed.to_string()
    } else if lower.ends_with("/chat/completions") {
        format!(
            "{}/responses",
            &trimmed[..trimmed.len() - "/chat/completions".len()]
        )
    } else {
        format!("{trimmed}/responses")
    }
}

pub(crate) const OPENAI_FAST_MODE_SERVICE_TIER: &str = "priority";

#[cfg(test)]
pub(crate) const OPENAI_RESPONSES_SERVICE_TIER_WHITELIST: &[&str] =
    &["auto", "default", "flex", "priority"];

pub(crate) fn adapt_body_for_backend(
    endpoint: &LlmEndpoint,
    api_key: &str,
    body: &Value,
    fast_mode: bool,
) -> Value {
    let mut adapted = body.clone();
    if endpoint.provider != "openai" || !codex_oauth_service::is_oauth_origin_auth(api_key) {
        return adapted;
    }
    let uses_chatgpt = uses_codex_chatgpt_backend(endpoint, api_key);
    let uses_plan = codex_oauth_service::is_chatgpt_plan_auth(api_key);
    if uses_plan {
        if let Some(map) = adapted.as_object_mut() {
            for key in [
                "background",
                "conversation",
                "max_output_tokens",
                "max_tool_calls",
                "metadata",
                "moderation",
                "multi_agent",
                "prompt",
                "prompt_cache_retention",
                "safety_identifier",
                "temperature",
                "top_logprobs",
                "top_p",
                "truncation",
                "user",
                "previous_response_id",
                "max_tokens",
                "max_completion_tokens",
            ] {
                map.remove(key);
            }
        }
    }
    if uses_chatgpt {
        strip_output_token_limits(&mut adapted);
    }
    if let Some(map) = adapted.as_object_mut() {
        if uses_chatgpt || uses_plan {
            map.insert("store".into(), json!(false));
            if uses_responses_api(endpoint) {
                map.insert("stream".into(), json!(true));
            }
        }
        if fast_mode {
            map.insert("service_tier".into(), json!(OPENAI_FAST_MODE_SERVICE_TIER));
        }
    }
    adapted
}

pub(crate) fn looks_like_output_token_limit_unsupported_error(message: &str) -> bool {
    let n = message.to_ascii_lowercase();
    [
        "max_output_tokens",
        "max_tokens",
        "max completion tokens",
        "max_completion_tokens",
        "maximum output tokens",
    ]
    .iter()
    .any(|p| n.contains(p))
        && [
            "unsupported",
            "not supported",
            "unknown parameter",
            "unrecognized parameter",
            "not recognized",
        ]
        .iter()
        .any(|p| n.contains(p))
}

pub(crate) fn strip_output_token_limits(body: &mut Value) {
    if let Some(map) = body.as_object_mut() {
        for key in OUTPUT_LIMIT_KEYS {
            map.remove(*key);
        }
    }
}

pub(crate) fn has_output_token_limit(body: &Value) -> bool {
    OUTPUT_LIMIT_KEYS.iter().any(|key| body.get(*key).is_some())
}

fn output_token_limit_cache_key(endpoint: &LlmEndpoint) -> String {
    format!(
        "{:?}|{}|{}",
        endpoint.api_format,
        endpoint.api_url,
        endpoint.model.trim().to_ascii_lowercase()
    )
}

fn output_token_limit_cache() -> &'static parking_lot::Mutex<HashSet<String>> {
    OUTPUT_TOKEN_LIMIT_UNSUPPORTED_CACHE.get_or_init(|| parking_lot::Mutex::new(HashSet::new()))
}

pub(crate) fn cached_output_token_limit_unsupported(endpoint: &LlmEndpoint) -> bool {
    output_token_limit_cache()
        .lock()
        .contains(&output_token_limit_cache_key(endpoint))
}

pub(crate) fn remember_output_token_limit_unsupported(endpoint: &LlmEndpoint) {
    output_token_limit_cache()
        .lock()
        .insert(output_token_limit_cache_key(endpoint));
}

pub(crate) const EMPTY_LLM_RESPONSE_ERROR_PREFIX: &str = "LLM 响应为空（";

pub(crate) fn ensure_non_empty_llm_content(
    content: String,
    endpoint: &LlmEndpoint,
    source: &str,
) -> Result<String, String> {
    if content.trim().is_empty() {
        Err(format!(
            "{EMPTY_LLM_RESPONSE_ERROR_PREFIX}{source}）：provider={}，model={}",
            endpoint.provider, endpoint.model
        ))
    } else {
        Ok(content)
    }
}

pub(crate) fn is_empty_llm_response_error(err: &str) -> bool {
    err.starts_with(EMPTY_LLM_RESPONSE_ERROR_PREFIX)
}

pub(crate) fn finalize_responses_sse_accumulated(
    accumulated: String,
    fallback_content: Option<String>,
    endpoint: &LlmEndpoint,
    source: &str,
) -> Result<String, String> {
    if !accumulated.is_empty() {
        return Ok(accumulated);
    }
    if let Some(content) = fallback_content.filter(|c| !c.is_empty()) {
        return Ok(content);
    }
    ensure_non_empty_llm_content(String::new(), endpoint, source)
}

pub(crate) fn extract_content(endpoint: &LlmEndpoint, json: &Value) -> Option<String> {
    match endpoint.api_format {
        ApiFormat::Anthropic => json["content"]
            .as_array()?
            .iter()
            .find_map(|item| item["text"].as_str().map(String::from)),
        ApiFormat::OpenaiCompat if uses_responses_api(endpoint) => json["output"]
            .as_array()?
            .iter()
            .filter(|item| item["type"].as_str() == Some("message"))
            .find_map(|item| {
                item["content"].as_array()?.iter().find_map(|part| {
                    (part["type"].as_str() == Some("output_text"))
                        .then(|| part["text"].as_str().map(String::from))
                        .flatten()
                })
            }),
        ApiFormat::OpenaiCompat => json["choices"][0]["message"]["content"]
            .as_str()
            .map(String::from),
    }
}

pub(super) fn validate_response_completion(json: &Value) -> Result<(), String> {
    let response = json
        .get("response")
        .filter(|v| v.is_object())
        .unwrap_or(json);
    if json.get("error").is_some_and(|e| !e.is_null())
        || response.get("error").is_some_and(|e| !e.is_null())
    {
        return Err("服务返回错误，无法使用本次响应。请检查服务配置后重试。".into());
    }
    if matches!(
        response["status"].as_str(),
        Some("incomplete" | "failed" | "cancelled" | "in_progress")
    ) {
        return Err("服务响应未完成，请重试。".into());
    }
    let reason = json["choices"][0]["finish_reason"]
        .as_str()
        .or_else(|| json["stop_reason"].as_str())
        .or_else(|| json["delta"]["stop_reason"].as_str());
    match reason {
        Some("length" | "max_tokens" | "model_context_window_exceeded") => {
            Err("服务响应因长度限制而截断，请缩短输入或提高输出上限后重试。".into())
        }
        Some("content_filter") => Err("服务因内容过滤未返回完整响应，请检查请求后重试。".into()),
        _ => Ok(()),
    }
}

pub(crate) fn extract_openai_compat_error_message(body_text: &str) -> Option<String> {
    let json = serde_json::from_str::<Value>(body_text).ok()?;
    let error = json.get("error").unwrap_or(&json);
    let raw_msg = error["message"]
        .as_str()
        .or_else(|| json["detail"].as_str())
        .or_else(|| json["message"].as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())?;
    let message = match error["code"].as_str() {
        Some("subscription_sharing_usage_limit_exceeded") => {
            "轻语的 ChatGPT 套餐额度已达上限，请在 ChatGPT 设置的 Usage 页面查看额度。"
        }
        Some("subscription_sharing_user_not_eligible") => {
            "当前 ChatGPT 账户或工作区未获准使用套餐接入，请检查账户与工作区权限。"
        }
        Some("subscription_sharing_usage_unavailable") => {
            "暂时无法检查 ChatGPT 套餐额度，请稍后重试。"
        }
        _ => raw_msg,
    };
    let details: Vec<_> = ["code", "param"]
        .into_iter()
        .filter_map(|key| {
            error[key]
                .as_str()
                .or_else(|| json[key].as_str())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| format!("{key}: {v}"))
        })
        .collect();
    Some(if details.is_empty() {
        message.to_string()
    } else {
        format!("{message} ({})", details.join(", "))
    })
}

pub(crate) fn is_terminal_provider_error(error: &str) -> bool {
    [
        "CHATGPT_PLAN_ERROR:",
        "API 返回错误 401",
        "API 返回错误 402",
        "API 返回错误 403",
        "subscription_sharing_usage_limit_exceeded",
        "subscription_sharing_user_not_eligible",
        "CHATGPT_REAUTH_REQUIRED",
        "CODEX_REAUTH_REQUIRED",
        "认证路线已更新",
        "账户已切换",
        "已退出登录",
        "登录已失效",
        "套餐使用未获授权",
    ]
    .iter()
    .any(|needle| error.contains(needle))
}

pub(crate) fn extract_api_error_message(endpoint: &LlmEndpoint, body_text: &str) -> String {
    match endpoint.api_format {
        ApiFormat::Anthropic => serde_json::from_str::<Value>(body_text)
            .ok()
            .and_then(|json| json["error"]["message"].as_str().map(String::from))
            .unwrap_or_else(|| body_text.to_string()),
        ApiFormat::OpenaiCompat => {
            extract_openai_compat_error_message(body_text).unwrap_or_else(|| body_text.to_string())
        }
    }
}
