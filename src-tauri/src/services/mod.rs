pub mod ai_polish_service;
pub mod alibaba_asr_service;
pub mod assistant_service;
pub mod audio_service;
pub mod codex_oauth_service;
pub mod download_service;
pub mod funasr_service;
pub mod glm_asr_service;
pub mod grok_build_oauth_service;
pub mod history_service;
pub mod jev_review;
pub mod jev_service;
pub mod jev_tasks;
pub mod llm_client;
pub mod llm_provider;
pub mod model_connection;
mod number_format;
#[cfg(test)]
mod number_format_tests;

pub(crate) fn prepare_dictation_text(text: &str, enabled: bool) -> std::borrow::Cow<'_, str> {
    if enabled {
        number_format::format_numbers(text).into()
    } else {
        text.into()
    }
}

mod oauth_callback;
mod oauth_device;
#[cfg(test)]
mod oauth_device_http_fixture;
pub mod profile_service;
pub mod qwen_hotword_service;
pub mod screen_capture_service;
pub mod screen_vision_service;
pub mod selection_service;
pub mod web_search_service;

#[cfg(test)]
mod ai_polish_transport_retry_tests;
#[cfg(test)]
mod codex_oauth_prewarm_tests;
#[cfg(test)]
mod deepseek_native_web_search_tests;
#[cfg(test)]
mod grok_build_oauth_tests;
#[cfg(test)]
mod jev_error_visibility_tests;
#[cfg(test)]
mod jev_service_tests;
#[cfg(test)]
mod jev_tasks_tests;
#[cfg(test)]
mod llm_endpoint_resolution_tests;
#[cfg(test)]
mod llm_reasoning_negotiation_tests;
#[cfg(test)]
mod openai_fast_mode_oauth_tests;
#[cfg(test)]
mod openrouter_regression_tests;
#[cfg(test)]
mod polish_operation_tests;

pub mod bing_search_service;
