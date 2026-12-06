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
pub(crate) mod local_itn;
mod local_itn_guard;
#[cfg(test)]
mod local_itn_guard_tests;
mod local_itn_identifiers;
mod local_itn_model;
#[cfg(test)]
mod local_itn_model_tests;
#[cfg(test)]
mod local_itn_r2_tests;
#[cfg(test)]
mod local_itn_tests;
pub mod model_connection;
mod number_format;
#[cfg(test)]
mod number_format_tests;

pub(crate) async fn prepare_local_dictation<'a>(
    app: &tauri::AppHandle,
    state: &crate::state::AppState,
    text: &'a str,
    enabled: bool,
) -> std::borrow::Cow<'a, str> {
    use tauri::Manager;

    let resources = enabled.then(|| app.path().resource_dir().ok()).flatten();
    local_itn::prepare(&state.local_itn, resources.as_deref(), text, enabled).await
}

#[cfg(test)]
pub(crate) fn prepare_dictation_text(text: &str, enabled: bool) -> std::borrow::Cow<'_, str> {
    if enabled {
        number_format::format_numbers(text).into()
    } else {
        text.into()
    }
}

mod oauth_callback;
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
