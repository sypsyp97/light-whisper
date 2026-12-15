use std::ops::ControlFlow;
use std::time::Duration;

use eventsource_stream::{Event, Eventsource};
use serde_json::Value;
use tokio_stream::StreamExt;

use crate::services::llm_provider::LlmEndpoint;

use super::events::{emit_stream_citations, emit_stream_error_event, emit_stream_event};
use super::protocol::{
    ensure_non_empty_llm_content, extract_content, extract_openai_compat_error_message,
    finalize_responses_sse_accumulated, validate_response_completion,
};
use super::request::LlmRequestOptions;

const STREAM_EVENT_TIMEOUT_SECS: u64 = 90;
const STREAM_TOTAL_TIMEOUT_SECS: u64 = 24 * 60 * 60;
pub(crate) const AI_POLISH_STREAM_PROGRESS_TIMEOUT_SECS: u64 = 45;

#[derive(Clone, Copy)]
struct StreamEmitter<'a> {
    app_handle: Option<&'a tauri::AppHandle>,
    event_name: Option<&'a str>,
    session_id: Option<u64>,
}

impl StreamEmitter<'_> {
    fn emit(&self, chunk: Option<&str>, tokens: usize) {
        emit_stream_event(
            self.app_handle,
            self.event_name,
            self.session_id,
            chunk,
            tokens,
        );
    }

    fn citations(&self, json: &Value) {
        emit_stream_citations(self.app_handle, self.event_name, self.session_id, json);
    }

    fn fail(&self, message: impl Into<String>) -> String {
        let message = message.into();
        emit_stream_error_event(self.app_handle, self.event_name, self.session_id, &message);
        message
    }

    fn parse_json(&self, data: &str) -> Result<Value, String> {
        serde_json::from_str(data)
            .map_err(|_| self.fail("服务返回了无效的流式数据，无法确认响应完整，请重试。"))
    }

    fn validate_completion(&self, json: &Value) -> Result<(), String> {
        validate_response_completion(json).map_err(|msg| self.fail(msg))
    }

    fn incomplete(&self) -> String {
        self.fail("流式连接在响应完成前中断，请重试。")
    }
}

pub(crate) fn stream_read_budget_at(
    now: tokio::time::Instant,
    started_at: tokio::time::Instant,
    last_progress_at: tokio::time::Instant,
    event_timeout: Duration,
    total_timeout: Duration,
    progress_timeout: Option<Duration>,
) -> Result<Duration, String> {
    let remaining = total_timeout
        .checked_sub(now.duration_since(started_at))
        .ok_or_else(|| format!("流式读取超过总预算（{} 秒）", total_timeout.as_secs()))?;
    let mut budget = event_timeout.min(remaining);
    if let Some(pt) = progress_timeout {
        let rem = pt
            .checked_sub(now.duration_since(last_progress_at))
            .ok_or_else(|| format!("流式输出停滞（{} 秒无新增内容）", pt.as_secs()))?;
        budget = budget.min(rem);
    }
    Ok(budget)
}

fn stream_timeout_error(
    started_at: tokio::time::Instant,
    last_progress_at: tokio::time::Instant,
    total_timeout: Duration,
    progress_timeout: Option<Duration>,
) -> String {
    let now = tokio::time::Instant::now();
    if now.duration_since(started_at) >= total_timeout {
        format!("流式读取超过总预算（{} 秒）", total_timeout.as_secs())
    } else if let Some(pt) =
        progress_timeout.filter(|pt| now.duration_since(last_progress_at) >= *pt)
    {
        format!("流式输出停滞（{} 秒无新增内容）", pt.as_secs())
    } else {
        format!("流式读取超时（{} 秒无数据）", STREAM_EVENT_TIMEOUT_SECS)
    }
}

pub(crate) fn stream_progress_timeout(options: LlmRequestOptions<'_>) -> Option<Duration> {
    options
        .stream_progress_timeout_secs
        .map(Duration::from_secs)
}

pub(crate) fn stream_total_timeout(options: LlmRequestOptions<'_>) -> Duration {
    Duration::from_secs(
        options
            .stream_total_timeout_secs
            .map(|v| v.min(600))
            .unwrap_or(STREAM_TOTAL_TIMEOUT_SECS),
    )
}

async fn drive_sse_stream(
    response: reqwest::Response,
    emitter: StreamEmitter<'_>,
    progress_timeout: Option<Duration>,
    total_timeout: Duration,
    mut handle: impl FnMut(Option<Event>) -> ControlFlow<Result<String, String>, bool>,
) -> Result<String, String> {
    let event_timeout = Duration::from_secs(STREAM_EVENT_TIMEOUT_SECS);
    let started_at = tokio::time::Instant::now();
    let mut last_progress_at = started_at;
    let mut stream = response.bytes_stream().eventsource();
    loop {
        let budget = stream_read_budget_at(
            tokio::time::Instant::now(),
            started_at,
            last_progress_at,
            event_timeout,
            total_timeout,
            progress_timeout,
        )
        .map_err(|msg| emitter.fail(msg))?;
        match tokio::time::timeout(budget, stream.next()).await {
            Ok(Some(Ok(event))) => match handle(Some(event)) {
                ControlFlow::Break(result) => return result,
                ControlFlow::Continue(progressed) => {
                    if progressed {
                        last_progress_at = tokio::time::Instant::now();
                    }
                }
            },
            Ok(Some(Err(e))) => return Err(emitter.fail(format!("流式读取失败: {e}"))),
            Ok(None) => {
                return match handle(None) {
                    ControlFlow::Break(result) => result,
                    ControlFlow::Continue(_) => Err(emitter.incomplete()),
                };
            }
            Err(_) => {
                return Err(emitter.fail(stream_timeout_error(
                    started_at,
                    last_progress_at,
                    total_timeout,
                    progress_timeout,
                )));
            }
        }
    }
}

pub async fn read_sse_stream(
    endpoint: &LlmEndpoint,
    response: reqwest::Response,
    app_handle: Option<&tauri::AppHandle>,
    event_name: Option<&str>,
    session_id: Option<u64>,
    progress_timeout: Option<Duration>,
    total_timeout: Duration,
) -> Result<String, String> {
    let emitter = StreamEmitter {
        app_handle,
        event_name,
        session_id,
    };
    let mut accumulated = String::new();
    let mut completed = false;
    let mut token_count = 0usize;
    drive_sse_stream(
        response,
        emitter,
        progress_timeout,
        total_timeout,
        |event| {
            let Some(event) = event else {
                return ControlFlow::Break(if completed {
                    ensure_non_empty_llm_content(
                        std::mem::take(&mut accumulated),
                        endpoint,
                        "openai_chat_sse_stop",
                    )
                } else {
                    Err(emitter.incomplete())
                });
            };
            let data = event.data.trim();
            if data.is_empty() {
                return ControlFlow::Continue(false);
            }
            if data == "[DONE]" {
                return ControlFlow::Break(ensure_non_empty_llm_content(
                    std::mem::take(&mut accumulated),
                    endpoint,
                    "openai_chat_sse_done",
                ));
            }
            let json = match emitter.parse_json(data) {
                Ok(v) => v,
                Err(e) => return ControlFlow::Break(Err(e)),
            };
            emitter.citations(&json);
            if json.get("error").is_some_and(|e| !e.is_null())
                || json["type"].as_str() == Some("error")
            {
                let detail = extract_openai_compat_error_message(data)
                    .unwrap_or_else(|| "服务报告错误，请检查服务设置后重试。".into());
                return ControlFlow::Break(Err(emitter.fail(format!("OpenAI 流式错误: {detail}"))));
            }
            let mut progressed = false;
            if let Some(content) = json["choices"][0]["delta"]["content"]
                .as_str()
                .filter(|c| !c.is_empty())
            {
                accumulated.push_str(content);
                token_count += 1;
                progressed = true;
                emitter.emit(Some(content), token_count);
            }
            if let Err(e) = emitter.validate_completion(&json) {
                return ControlFlow::Break(Err(e));
            }
            completed |= json["choices"][0]["finish_reason"].as_str() == Some("stop");
            ControlFlow::Continue(progressed)
        },
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn read_openai_responses_sse_stream(
    response: reqwest::Response,
    endpoint: &LlmEndpoint,
    app_handle: Option<&tauri::AppHandle>,
    event_name: Option<&str>,
    session_id: Option<u64>,
    progress_timeout: Option<Duration>,
    total_timeout: Duration,
    require_completed: bool,
) -> Result<String, String> {
    let emitter = StreamEmitter {
        app_handle,
        event_name,
        session_id,
    };
    let mut accumulated = String::new();
    let mut fallback_content: Option<String> = None;
    let mut token_count = 0usize;
    let plan_incomplete =
        || emitter.fail("CHATGPT_PLAN_ERROR: Responses 响应未完成，未收到 response.completed。");
    drive_sse_stream(
        response,
        emitter,
        progress_timeout,
        total_timeout,
        |event| {
            let Some(event) = event else {
                return ControlFlow::Break(Err(if require_completed {
                    plan_incomplete()
                } else {
                    emitter.incomplete()
                }));
            };
            let data = event.data.trim();
            if data.is_empty() {
                return ControlFlow::Continue(false);
            }
            if data == "[DONE]" {
                return ControlFlow::Break(if require_completed {
                    Err(plan_incomplete())
                } else {
                    finalize_responses_sse_accumulated(
                        std::mem::take(&mut accumulated),
                        fallback_content.take(),
                        endpoint,
                        "openai_responses_sse_done",
                    )
                });
            }
            let json = match emitter.parse_json(data) {
                Ok(v) => v,
                Err(e) => return ControlFlow::Break(Err(e)),
            };
            if json.get("error").is_some_and(|e| !e.is_null()) {
                let detail = extract_openai_compat_error_message(data)
                    .unwrap_or_else(|| "服务报告错误，请检查服务设置后重试。".into());
                return ControlFlow::Break(Err(
                    emitter.fail(format!("Responses 流式错误: {detail}"))
                ));
            }
            emitter.citations(&json);
            if fallback_content.is_none() {
                fallback_content = extract_content(endpoint, &json)
                    .or_else(|| extract_content(endpoint, &json["response"]));
            }
            match json["type"].as_str() {
                Some("response.output_text.delta") => {
                    if let Some(delta) = json["delta"].as_str().filter(|d| !d.is_empty()) {
                        accumulated.push_str(delta);
                        token_count += 1;
                        emitter.emit(Some(delta), token_count);
                        return ControlFlow::Continue(true);
                    }
                    ControlFlow::Continue(false)
                }
                Some("response.output_text.done") => {
                    if let Some(text) = json["text"].as_str() {
                        let (should_emit, progressed) =
                            apply_responses_done_text(&mut accumulated, text);
                        if should_emit {
                            token_count += 1;
                            emitter.emit(Some(text), token_count);
                        }
                        return ControlFlow::Continue(progressed);
                    }
                    ControlFlow::Continue(false)
                }
                Some("response.completed") => {
                    if let Err(e) = emitter.validate_completion(&json) {
                        return ControlFlow::Break(Err(e));
                    }
                    if require_completed && json["response"]["status"].as_str() != Some("completed")
                    {
                        return ControlFlow::Break(Err(plan_incomplete()));
                    }
                    let text = if accumulated.is_empty() {
                        extract_content(endpoint, &json["response"])
                            .or_else(|| fallback_content.take())
                            .unwrap_or_default()
                    } else {
                        std::mem::take(&mut accumulated)
                    };
                    ControlFlow::Break(ensure_non_empty_llm_content(
                        text,
                        endpoint,
                        "openai_responses_sse_completed",
                    ))
                }
                Some("response.failed" | "error" | "response.incomplete") => {
                    let msg = extract_openai_compat_error_message(&json["response"].to_string())
                        .or_else(|| extract_openai_compat_error_message(data))
                        .unwrap_or_else(|| {
                            match json["response"]["incomplete_details"]["reason"].as_str() {
                                Some("max_output_tokens") => "响应达到输出长度上限，未完成生成。",
                                Some("content_filter") => "响应因内容过滤未完成。",
                                _ => "服务未完成响应，请检查服务状态后重试。",
                            }
                            .into()
                        });
                    let prefix = if require_completed {
                        "CHATGPT_PLAN_ERROR: "
                    } else {
                        ""
                    };
                    ControlFlow::Break(Err(
                        emitter.fail(format!("{prefix}Responses 流式错误: {msg}"))
                    ))
                }
                _ => ControlFlow::Continue(false),
            }
        },
    )
    .await
}

pub async fn read_anthropic_sse_stream(
    endpoint: &LlmEndpoint,
    response: reqwest::Response,
    app_handle: Option<&tauri::AppHandle>,
    event_name: Option<&str>,
    session_id: Option<u64>,
    progress_timeout: Option<Duration>,
    total_timeout: Duration,
) -> Result<String, String> {
    let emitter = StreamEmitter {
        app_handle,
        event_name,
        session_id,
    };
    let mut accumulated = String::new();
    let mut output_tokens = 0usize;
    drive_sse_stream(
        response,
        emitter,
        progress_timeout,
        total_timeout,
        |event| {
            let Some(event) = event else {
                return ControlFlow::Break(Err(emitter.incomplete()));
            };
            match event.event.as_str() {
                "message_start" | "message_delta" => {
                    let json = match emitter.parse_json(&event.data) {
                        Ok(v) => v,
                        Err(e) => return ControlFlow::Break(Err(e)),
                    };
                    if let Err(e) = emitter.validate_completion(&json) {
                        return ControlFlow::Break(Err(e));
                    }
                    let tokens = json["usage"]["output_tokens"]
                        .as_u64()
                        .or_else(|| json["message"]["usage"]["output_tokens"].as_u64())
                        .map(|v| v as usize);
                    if let Some(tokens) = tokens.filter(|t| *t > output_tokens) {
                        output_tokens = tokens;
                        emitter.emit(None, output_tokens);
                        return ControlFlow::Continue(true);
                    }
                    ControlFlow::Continue(false)
                }
                "content_block_delta" => {
                    let json = match emitter.parse_json(&event.data) {
                        Ok(v) => v,
                        Err(e) => return ControlFlow::Break(Err(e)),
                    };
                    if matches!(json["delta"]["type"].as_str(), Some("text_delta") | None) {
                        if let Some(text) = json["delta"]["text"].as_str().filter(|t| !t.is_empty())
                        {
                            accumulated.push_str(text);
                            emitter.emit(Some(text), output_tokens);
                            return ControlFlow::Continue(true);
                        }
                    }
                    ControlFlow::Continue(false)
                }
                "message_stop" => ControlFlow::Break(ensure_non_empty_llm_content(
                    std::mem::take(&mut accumulated),
                    endpoint,
                    "anthropic_sse_message_stop",
                )),
                "error" => {
                    let msg = serde_json::from_str::<Value>(&event.data)
                        .ok()
                        .and_then(|j| j["error"]["message"].as_str().map(String::from))
                        .unwrap_or_else(|| "服务报告错误，请检查服务设置后重试。".into());
                    ControlFlow::Break(Err(emitter.fail(format!("Anthropic 流式错误: {msg}"))))
                }
                _ => ControlFlow::Continue(false),
            }
        },
    )
    .await
}

pub(crate) fn apply_responses_done_text(accumulated: &mut String, text: &str) -> (bool, bool) {
    if text.is_empty() {
        return (false, false);
    }
    if accumulated.is_empty() {
        accumulated.push_str(text);
        return (true, true);
    }
    if text.len() > accumulated.len() && text.starts_with(accumulated.as_str()) {
        accumulated.clear();
        accumulated.push_str(text);
        return (false, true);
    }
    (false, false)
}
