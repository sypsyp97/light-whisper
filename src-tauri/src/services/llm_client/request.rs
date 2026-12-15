use serde_json::{json, Value};

use crate::services::llm_provider::{self, LlmEndpoint};
use crate::state::user_profile::{ApiFormat, LlmReasoningMode};

use super::protocol::request_uses_responses_api;

#[derive(Clone, Copy, Default)]
pub struct LlmRequestOptions<'a> {
    pub auth_context: Option<(&'a tauri::AppHandle, &'a crate::state::AppState)>,
    pub stream: bool,
    pub json_output: bool,
    pub reasoning_mode: LlmReasoningMode,
    pub stream_event: Option<&'a str>,
    pub session_id: Option<u64>,
    pub web_search: bool,
    pub openai_fast_mode: bool,
    pub stream_progress_timeout_secs: Option<u64>,
    pub stream_total_timeout_secs: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct LlmImageInput {
    pub mime_type: String,
    pub data_base64: String,
}

#[derive(Debug, Clone)]
pub struct LlmUserInput {
    pub text: String,
    pub images: Vec<LlmImageInput>,
}

impl From<&str> for LlmUserInput {
    fn from(value: &str) -> Self {
        Self {
            text: value.to_string(),
            images: Vec::new(),
        }
    }
}

fn push_tool(body: &mut Value, tool: Value) {
    match body.get_mut("tools") {
        Some(Value::Array(arr)) => arr.push(tool),
        _ => body["tools"] = json!([tool]),
    }
}

fn data_url(image: &LlmImageInput) -> String {
    format!("data:{};base64,{}", image.mime_type, image.data_base64)
}

fn format_user_content(
    user_input: &LlmUserInput,
    plain_if_no_images: bool,
    text_type: &str,
    map_image: impl Fn(&LlmImageInput) -> Value,
) -> Value {
    if plain_if_no_images && user_input.images.is_empty() {
        return json!(user_input.text);
    }
    let mut content = vec![json!({ "type": text_type, "text": user_input.text })];
    content.extend(user_input.images.iter().map(map_image));
    Value::Array(content)
}

pub fn build_llm_body(
    endpoint: &LlmEndpoint,
    system_prompt: &str,
    user_input: &LlmUserInput,
    options: LlmRequestOptions<'_>,
) -> Value {
    match endpoint.api_format {
        ApiFormat::Anthropic => {
            let content = format_user_content(user_input, true, "text", |img| {
                json!({
                    "type": "image",
                    "source": { "type": "base64", "media_type": img.mime_type, "data": img.data_base64 },
                })
            });
            let mut body = json!({
                "model": endpoint.model,
                "max_tokens": 16384,
                "system": [{"type": "text", "text": system_prompt, "cache_control": {"type": "ephemeral"}}],
                "messages": [{"role": "user", "content": content}],
                "stream": options.stream,
            });
            if options.web_search {
                push_tool(
                    &mut body,
                    json!({"type": "web_search_20250305", "name": "web_search", "max_uses": 3}),
                );
            }
            body
        }
        ApiFormat::OpenaiCompat => {
            let is_responses = request_uses_responses_api(endpoint);
            let mut body = if is_responses {
                let content = format_user_content(
                    user_input,
                    false,
                    "input_text",
                    |img| json!({ "type": "input_image", "image_url": data_url(img) }),
                );
                let dev = if options.json_output {
                    "Output json."
                } else {
                    "Follow the system instructions exactly."
                };
                json!({
                    "model": endpoint.model,
                    "instructions": system_prompt,
                    "input": [
                        {"role": "developer", "content": [{"type": "input_text", "text": dev}]},
                        {"role": "user", "content": content},
                    ],
                })
            } else {
                let content = format_user_content(
                    user_input,
                    true,
                    "text",
                    |img| json!({ "type": "image_url", "image_url": { "url": data_url(img) } }),
                );
                json!({
                    "model": endpoint.model,
                    "messages": [
                        {"role": "system", "content": system_prompt},
                        {"role": "user", "content": content},
                    ],
                })
            };

            if options.json_output {
                if is_responses {
                    body["text"] = json!({ "format": { "type": "json_object" } });
                } else {
                    body["response_format"] = json!({ "type": "json_object" });
                }
            }
            llm_provider::apply_reasoning_controls(
                endpoint,
                is_responses,
                &mut body,
                options.reasoning_mode,
            );
            if options.stream
                && !(options.json_output
                    && !is_responses
                    && llm_provider::is_cerebras_like_endpoint(endpoint))
            {
                body["stream"] = json!(true);
            }
            if options.web_search {
                let tool = if is_responses {
                    json!({"type": "web_search"})
                } else {
                    json!({"type": "web_search_preview", "web_search_preview": {}})
                };
                push_tool(&mut body, tool);
            }
            body
        }
    }
}
