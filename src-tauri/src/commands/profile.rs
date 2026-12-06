use std::path::PathBuf;
use std::sync::atomic::Ordering;

use crate::services::llm_client::{LlmRequestOptions, LlmUserInput};
use crate::services::{
    codex_oauth_service, history_service, llm_client, llm_provider, profile_service,
};
use crate::state::user_profile::*;
use crate::state::AppState;
use crate::utils::paths;

const PROFILE_EXPORT_FILE_NAME: &str = "light-whisper-profile.json";

#[tauri::command]
pub async fn submit_user_correction(
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    original: String,
    corrected: String,
    raw_original: Option<String>,
) -> Result<(), String> {
    let corrections = extract_corrections_via_llm(
        &app_handle,
        &state,
        raw_original.as_deref(),
        &original,
        &corrected,
    )
    .await;
    let fallback_corrections = if corrections.is_empty() {
        let mut baselines = Vec::with_capacity(2);
        if let Some(raw) = raw_original.as_deref() {
            baselines.push(raw);
        }
        baselines.push(original.as_str());
        profile_service::collect_diff_correction_pairs(&baselines, &corrected)
    } else {
        Vec::new()
    };

    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        if !corrections.is_empty() {
            profile_service::learn_from_structured(
                profile,
                &corrections,
                &[],
                CorrectionSource::User,
            );
        } else if !fallback_corrections.is_empty() {
            profile_service::learn_from_structured(
                profile,
                &fallback_corrections,
                &[],
                CorrectionSource::User,
            );
        } else {
            profile_service::learn_from_correction(
                profile,
                &original,
                &corrected,
                CorrectionSource::User,
            );
        }
    });
    Ok(())
}

async fn extract_corrections_via_llm(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    raw_original: Option<&str>,
    before: &str,
    after: &str,
) -> Vec<(String, String)> {
    let config = state.llm_provider_config();
    let endpoint = llm_provider::endpoint_for_config(&config);
    let manual_key = llm_provider::load_api_key_for_provider(app_handle, &endpoint.provider);
    let api_key = match codex_oauth_service::resolve_api_key_for_provider_with_auth_mode(
        app_handle,
        state,
        &endpoint.provider,
        &manual_key,
        config.openai_auth_mode,
        config.xai_auth_mode,
    )
    .await
    {
        Ok(api_key) => api_key,
        Err(err) => {
            log::warn!("用户纠错 LLM 鉴权解析失败: {}", err);
            return Vec::new();
        }
    };
    if api_key.is_empty() {
        return Vec::new();
    }

    let prompt = if let Some(raw) = raw_original.filter(|value| !value.trim().is_empty()) {
        format!(
            "对比以下三段文本，提取应该写入学习规则的词级纠错。\n\
             ASR 原文（润色前）：{}\n\
             当前显示文本：{}\n\
             用户修改后：{}\n\n\
             以 JSON 数组输出，每项 {{\"from\":\"原词\",\"to\":\"改后词\"}}。\n\
             优先提取稳定、可复用的识别纠错或术语纠错。\n\
             如果用户最终文本已经和 ASR 原文一致，说明是当前显示文本把内容改坏了，此时提取“当前显示文本 -> 用户修改后”。\n\
             如果用户最终文本修正了 ASR 原文里的错误，也提取“ASR 原文 -> 用户修改后”。\n\
             同一处只保留最直接的一条映射，不要输出整句。如无有效差异输出空数组 []。",
            raw, before, after
        )
    } else {
        format!(
            "对比以下两句话，提取用户修改的词级别纠错。\n\
             修改前：{}\n修改后：{}\n\n\
             以 JSON 数组输出，每项 {{\"from\":\"原词\",\"to\":\"改后词\"}}。\n\
             只输出被改动的词/短语，不要输出整句。如无差异输出空数组 []。",
            before, after
        )
    };

    let system = "你是文本差异提取工具，只输出 JSON。";
    let opts = LlmRequestOptions {
        auth_context: Some((app_handle, state)),
        json_output: true,
        reasoning_mode: config.polish_reasoning_mode(),
        ..Default::default()
    };

    let body = llm_client::build_llm_body(
        &endpoint,
        system,
        &LlmUserInput::from(prompt.as_str()),
        opts,
    );

    let raw = match llm_client::send_llm_request(
        &state.http_client,
        &endpoint,
        &api_key,
        &body,
        prompt.len(),
        None,
        opts,
    )
    .await
    {
        Ok(content) => content,
        Err(err) => {
            log::warn!("用户纠错 LLM 请求失败: {}", err);
            return Vec::new();
        }
    };

    let raw = raw.trim();
    if raw.is_empty() {
        log::warn!("用户纠错 LLM 响应中未找到文本内容");
        return Vec::new();
    }

    log::info!("用户纠错 LLM 响应完成 ({}字符)", raw.chars().count());

    let pairs = parse_correction_pairs(raw);
    if pairs.is_empty() {
        log::info!("LLM 未提取到词级纠错，回退到本地 diff 学习");
        Vec::new()
    } else {
        log::info!("LLM 提取到 {} 条用户纠错", pairs.len());
        pairs
    }
}

fn parse_correction_pairs(raw: &str) -> Vec<(String, String)> {
    let extract = |arr: &[serde_json::Value]| -> Vec<(String, String)> {
        arr.iter()
            .filter_map(|item| {
                let from = item["from"].as_str()?;
                let to = item["to"].as_str()?;
                (!from.is_empty() && !to.is_empty() && from != to)
                    .then(|| (from.to_string(), to.to_string()))
            })
            .collect()
    };

    if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(raw) {
        return extract(&arr);
    }
    if let Ok(obj) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(map) = obj.as_object() {
            for val in map.values() {
                if let Some(arr) = val.as_array() {
                    let pairs = extract(arr);
                    if !pairs.is_empty() {
                        return pairs;
                    }
                }
            }
        }
    }
    Vec::new()
}

#[tauri::command]
pub async fn get_user_profile(state: tauri::State<'_, AppState>) -> Result<UserProfile, String> {
    Ok(state.snapshot_profile())
}

#[tauri::command]
pub fn get_profile_save_status() -> profile_service::ProfileSaveStatus {
    profile_service::profile_save_status()
}

#[tauri::command]
pub async fn retry_profile_save(state: tauri::State<'_, AppState>) -> Result<(), String> {
    profile_service::save_profile_async(state.inner())
        .await
        .map_err(|error| {
            log::warn!("重试保存用户画像失败: {error}");
            "保存设置失败，请重试".to_string()
        })
}

#[tauri::command]
pub async fn set_local_number_formatting(
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.local_number_formatting = enabled;
    });
    Ok(())
}

#[tauri::command]
pub async fn local_number_model(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    download: bool,
) -> Result<Option<bool>, String> {
    use tauri::Manager;

    let resources = app
        .path()
        .resource_dir()
        .map_err(|error| error.to_string())?;
    state.local_itn.model_status(&resources, download).await
}

#[tauri::command]
pub async fn set_autostart_minimized(
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    let previous = state
        .update_profile_mut(|profile| std::mem::replace(&mut profile.autostart_minimized, enabled));
    if let Err(error) = profile_service::save_profile_async(state.inner()).await {
        state.update_profile_mut(|profile| profile.autostart_minimized = previous);
        return Err(error);
    }
    Ok(())
}

#[tauri::command]
pub async fn set_history_settings(
    state: tauri::State<'_, AppState>,
    enabled: bool,
    save_audio: bool,
    retention_days: u32,
) -> Result<(), String> {
    if retention_days > 3650 {
        return Err("历史保留天数不能超过 3650 天".into());
    }

    history_service::cleanup(retention_days).await?;
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.history_settings = HistorySettings {
            enabled,
            save_audio: enabled && save_audio,
            retention_days,
        };
    });
    Ok(())
}

#[tauri::command]
pub async fn set_app_profile_rules(
    state: tauri::State<'_, AppState>,
    rules: Vec<AppProfileRule>,
) -> Result<(), String> {
    if rules.len() > profile_service::MAX_APP_PROFILE_RULES {
        return Err(format!(
            "按应用规则最多允许 {} 条",
            profile_service::MAX_APP_PROFILE_RULES
        ));
    }
    if rules.iter().any(|rule| rule.process_name.trim().is_empty()) {
        return Err("每条按应用规则都必须填写进程名".into());
    }
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.app_profile_rules = rules;
        profile_service::sanitize_app_profile_rules(profile);
    });
    Ok(())
}

#[tauri::command]
pub async fn add_hot_word(
    state: tauri::State<'_, AppState>,
    text: String,
    weight: u8,
) -> Result<(), String> {
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile_service::add_hot_word(profile, text, weight);
    });
    Ok(())
}

#[tauri::command]
pub async fn remove_hot_word(
    state: tauri::State<'_, AppState>,
    text: String,
) -> Result<(), String> {
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile_service::remove_hot_word(profile, &text);
    });
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_llm_provider_config(
    _app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    active: String,
    custom_base_url: Option<String>,
    custom_model: Option<String>,
    polish_reasoning_mode: Option<LlmReasoningMode>,
    assistant_reasoning_mode: Option<LlmReasoningMode>,
    assistant_use_separate_model: Option<bool>,
    assistant_model: Option<String>,
    assistant_provider: Option<String>,
    assistant_provider_set: Option<bool>,
    openai_auth_mode: Option<crate::state::user_profile::OpenaiAuthMode>,
    xai_auth_mode: Option<crate::state::user_profile::XaiAuthMode>,
) -> Result<(), String> {
    let active_uses_custom_endpoint = active == "custom"
        || state.with_profile(|profile| {
            profile
                .llm_provider
                .custom_providers
                .iter()
                .any(|provider| provider.id == active)
        });
    let (normalized_base_url, normalized_model) = normalize_llm_config_update_fields(
        active_uses_custom_endpoint,
        custom_base_url,
        custom_model,
    )?;
    let assistant_model_provided = assistant_model.is_some();
    let normalized_assistant_model = assistant_model
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let normalized_assistant_provider = normalize_optional_string_update(assistant_provider);

    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.llm_provider.active = active.clone();
        if let Some(mode) = polish_reasoning_mode {
            profile.llm_provider.polish_reasoning_mode = Some(mode);
            profile.llm_provider.reasoning_mode = mode;
        }
        if let Some(mode) = assistant_reasoning_mode {
            profile.llm_provider.assistant_reasoning_mode = Some(mode);
        }
        if let Some(enabled) = assistant_use_separate_model {
            profile.llm_provider.assistant_use_separate_model = enabled;
        }
        if assistant_model_provided {
            profile.llm_provider.assistant_model = normalized_assistant_model.clone();
        }
        if optional_field_update_requested(&normalized_assistant_provider, assistant_provider_set) {
            profile.llm_provider.assistant_provider = normalized_assistant_provider.clone();
        }
        if let Some(mode) = openai_auth_mode {
            profile.llm_provider.openai_auth_mode = Some(mode);
        }
        if let Some(mode) = xai_auth_mode {
            profile.llm_provider.xai_auth_mode = Some(mode);
        }

        if let Some(cp) = profile
            .llm_provider
            .custom_providers
            .iter_mut()
            .find(|p| p.id == active)
        {
            if let Some(ref url) = normalized_base_url {
                cp.base_url = url.clone();
            }
            if let Some(ref model) = normalized_model {
                cp.model = model.clone();
            }
        } else if active == "custom" {
            profile.llm_provider.custom_base_url = normalized_base_url.clone();
            profile.llm_provider.custom_model = normalized_model.clone();
        } else {
            profile.llm_provider.custom_model = normalized_model.clone();
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn set_screen_vision_config(
    state: tauri::State<'_, AppState>,
    enabled: bool,
    provider: Option<String>,
    model: Option<String>,
) -> Result<(), String> {
    let provider = provider
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let model = model
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    if enabled {
        let valid = state.with_profile(|profile| {
            let mut config = profile.llm_provider.clone();
            config.screen_vision_enabled = true;
            config.screen_vision_provider = provider.clone();
            config.screen_vision_model = model.clone();
            config.has_valid_screen_vision_model()
        });
        if !valid {
            return Err("请选择有效的视觉模型供应商和模型".to_string());
        }
    }

    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.llm_provider.screen_vision_enabled = enabled;
        if provider.is_some() {
            profile.llm_provider.screen_vision_provider = provider.clone();
        }
        if model.is_some() {
            profile.llm_provider.screen_vision_model = model.clone();
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn get_screen_vision_api_key(
    app_handle: tauri::AppHandle,
    provider: String,
) -> Result<String, String> {
    let provider = provider.trim();
    if provider.is_empty() {
        return Err("视觉模型供应商不能为空".to_string());
    }
    Ok(llm_provider::load_api_key_for_provider(
        &app_handle,
        provider,
    ))
}

#[tauri::command]
pub async fn set_screen_vision_api_key(
    app_handle: tauri::AppHandle,
    provider: String,
    api_key: String,
) -> Result<(), String> {
    let provider = provider.trim();
    if provider.is_empty() {
        return Err("视觉模型供应商不能为空".to_string());
    }
    let keyring_user = llm_provider::keyring_user_for_provider(provider);
    llm_provider::save_or_delete_api_key(&app_handle, &keyring_user, api_key.trim())
}

#[tauri::command]
pub async fn get_llm_reasoning_support(
    provider: String,
    base_url: Option<String>,
    model: Option<String>,
    api_format: Option<ApiFormat>,
    reasoning_mode: Option<LlmReasoningMode>,
) -> Result<llm_provider::LlmReasoningSupport, String> {
    let endpoint = llm_provider::endpoint_for_preview(
        provider.trim(),
        base_url.as_deref(),
        model.as_deref(),
        api_format.unwrap_or(ApiFormat::OpenaiCompat),
    );
    let uses_responses_api = llm_provider::endpoint_uses_responses_api(&endpoint);
    Ok(match reasoning_mode {
        Some(mode) => llm_provider::reasoning_support_for_mode(&endpoint, uses_responses_api, mode),
        None => llm_provider::reasoning_support(&endpoint, uses_responses_api),
    })
}

fn validate_provider_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("provider 名称不能为空".into());
    }
    if name.chars().count() > 128 {
        return Err("provider 名称过长（最多 128 字符）".into());
    }
    Ok(name.to_string())
}

fn validate_provider_base_url(base_url: &str) -> Result<String, String> {
    let url = base_url.trim();
    if url.is_empty() {
        return Err("base_url 不能为空".into());
    }
    let parsed = reqwest::Url::parse(url).map_err(|err| format!("非法 base_url: {}", err))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "base_url 仅支持 http/https，收到 scheme: {}",
                other
            ))
        }
    }
    Ok(url.trim_end_matches('/').to_string())
}

fn validate_provider_model(model: &str) -> Result<String, String> {
    let model = model.trim();
    if model.is_empty() {
        return Err("model 不能为空".into());
    }
    Ok(model.to_string())
}

fn normalize_custom_provider_fields(
    name: &str,
    base_url: &str,
    model: &str,
) -> Result<(String, String, String), String> {
    let normalized_name = validate_provider_name(name)?;
    let normalized_url = validate_provider_base_url(base_url)?;
    let normalized_model = validate_provider_model(model)?;
    Ok((normalized_name, normalized_url, normalized_model))
}

fn normalize_llm_config_update_fields(
    active_uses_custom_endpoint: bool,
    custom_base_url: Option<String>,
    custom_model: Option<String>,
) -> Result<(Option<String>, Option<String>), String> {
    let normalized_base_url = match custom_base_url {
        Some(value) if value.trim().is_empty() => None,
        Some(value) if active_uses_custom_endpoint => Some(validate_provider_base_url(&value)?),
        Some(value) => Some(value.trim().to_string()),
        None => None,
    };
    let normalized_model = match custom_model {
        Some(value) if value.trim().is_empty() => None,
        Some(value) if active_uses_custom_endpoint => Some(validate_provider_model(&value)?),
        Some(value) => Some(value.trim().to_string()),
        None => None,
    };

    Ok((normalized_base_url, normalized_model))
}

fn normalize_optional_string_update(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn optional_field_update_requested<T>(value: &Option<T>, field_set: Option<bool>) -> bool {
    field_set.unwrap_or(value.is_some())
}

fn normalize_profile_export_path(mut path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension("json");
    }
    path
}

#[tauri::command]
pub async fn add_custom_provider(
    state: tauri::State<'_, AppState>,
    name: String,
    base_url: String,
    model: String,
    api_format: ApiFormat,
) -> Result<String, String> {
    let (name, base_url, model) = normalize_custom_provider_fields(&name, &base_url, &model)?;

    use rand::Rng;
    let mut rng = rand::thread_rng();
    let mut id = format!(
        "custom_{}_{:08x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
        rng.gen::<u32>()
    );
    let assigned_id = profile_service::update_profile_and_schedule(state.inner(), |profile| {
        while profile
            .llm_provider
            .custom_providers
            .iter()
            .any(|p| p.id == id)
        {
            id = format!("custom_{:016x}", rng.gen::<u64>());
        }
        let provider = CustomProvider {
            id: id.clone(),
            name: name.clone(),
            base_url: base_url.clone(),
            model: model.clone(),
            api_format,
        };
        profile.llm_provider.custom_providers.push(provider);
        id.clone()
    });
    Ok(assigned_id)
}

#[tauri::command]
pub async fn update_custom_provider(
    state: tauri::State<'_, AppState>,
    id: String,
    name: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
    api_format: Option<ApiFormat>,
) -> Result<(), String> {
    let normalized_name = match name.as_deref() {
        Some(n) => Some(validate_provider_name(n)?),
        None => None,
    };
    let normalized_url = match base_url.as_deref() {
        Some(u) => Some(validate_provider_base_url(u)?),
        None => None,
    };
    let normalized_model = match model.as_deref() {
        Some(m) => Some(validate_provider_model(m)?),
        None => None,
    };

    let found = profile_service::update_profile_and_schedule(state.inner(), |profile| {
        if let Some(cp) = profile
            .llm_provider
            .custom_providers
            .iter_mut()
            .find(|p| p.id == id)
        {
            if let Some(n) = &normalized_name {
                cp.name = n.clone();
            }
            if let Some(u) = &normalized_url {
                cp.base_url = u.clone();
            }
            if let Some(m) = &normalized_model {
                cp.model = m.clone();
            }
            if let Some(f) = api_format {
                cp.api_format = f;
            }
            true
        } else {
            false
        }
    });
    if !found {
        return Err(format!("找不到自定义服务商: {}", id));
    }
    Ok(())
}

#[tauri::command]
pub async fn remove_custom_provider(
    _app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        let fallback_provider = profile.llm_provider.fallback_provider_after_removal(&id);
        profile.llm_provider.custom_providers.retain(|p| p.id != id);
        if profile.llm_provider.active == id {
            profile.llm_provider.active = fallback_provider;
        }
        if profile.llm_provider.assistant_provider.as_deref() == Some(&*id) {
            profile.llm_provider.assistant_provider = None;
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn set_translation_target(
    state: tauri::State<'_, AppState>,
    target: Option<String>,
) -> Result<bool, String> {
    let target = target
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let auto_enabled_polish =
        target.is_some() && !state.profile.ai_polish_enabled.load(Ordering::Acquire);

    if auto_enabled_polish {
        state
            .profile
            .ai_polish_enabled
            .store(true, Ordering::Release);
    }

    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.translation_target = target;
    });
    Ok(auto_enabled_polish)
}

#[tauri::command]
pub async fn set_translation_hotkey(
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    shortcut: Option<String>,
) -> Result<(), String> {
    let normalized = shortcut
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    crate::commands::hotkey::register_translation_hotkey_inner(app_handle, normalized.clone())
        .map_err(|err| err.to_string())?;

    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.translation_hotkey = normalized;
    });
    Ok(())
}

#[tauri::command]
pub async fn set_openai_fast_mode(
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.llm_provider.openai_fast_mode = enabled;
    });
    Ok(())
}

#[tauri::command]
pub async fn set_custom_prompt(
    state: tauri::State<'_, AppState>,
    prompt: Option<String>,
) -> Result<(), String> {
    let prompt = prompt
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    profile_service::update_profile_and_schedule(state.inner(), |p| {
        p.custom_prompt = prompt;
    });
    Ok(())
}

#[tauri::command]
pub async fn set_polish_structure_level(
    state: tauri::State<'_, AppState>,
    level: PolishStructureLevel,
) -> Result<(), String> {
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.polish_structure_level = level;
    });
    Ok(())
}

#[tauri::command]
pub async fn export_user_profile(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
) -> Result<Option<String>, String> {
    let data = serde_json::to_string_pretty(&state.snapshot_profile())
        .map_err(|e| format!("序列化失败: {}", e))?;

    let mut dialog = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .add_filter("JSON", &["json"])
        .set_file_name(PROFILE_EXPORT_FILE_NAME);
    if let Some(dir) = dirs::download_dir() {
        dialog = dialog.set_directory(dir);
    }
    let selected_path = dialog.save_file().await;

    let Some(path) =
        selected_path.map(|file| normalize_profile_export_path(file.path().to_path_buf()))
    else {
        return Ok(None);
    };

    tokio::fs::write(&path, data)
        .await
        .map_err(|e| format!("写入导出文件失败: {}", e))?;
    Ok(Some(paths::strip_win_prefix(&path)))
}

#[tauri::command]
pub async fn import_user_profile(
    _app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    json_data: String,
) -> Result<(), String> {
    let imported: UserProfile =
        serde_json::from_str(&json_data).map_err(|e| format!("解析画像数据失败: {}", e))?;
    state.update_profile_mut(|profile| {
        *profile = imported;
        profile_service::normalize_profile(profile);
    });
    profile_service::save_profile_async(state.inner())
        .await
        .map_err(|e| format!("保存用户画像失败: {}", e))?;
    Ok(())
}

pub async fn run_correction_validation(
    app_handle: &tauri::AppHandle,
    state: &AppState,
) -> Result<u32, String> {
    let ai_corrections: Vec<(String, String)> = state.with_profile(|p| {
        p.correction_patterns
            .iter()
            .filter(|c| c.source == CorrectionSource::Ai)
            .map(|c| (c.original.clone(), c.corrected.clone()))
            .collect()
    });

    if ai_corrections.is_empty() {
        update_validation_timestamp(state);
        return Ok(0);
    }

    let jev = state.with_profile(|profile| profile.jev.clone());
    if jev.correction_review {
        let key = crate::services::jev_service::load_api_key_for_provider(app_handle, jev.provider)
            .unwrap_or_default();
        if let Some(invalid) = crate::services::jev_review::review_corrections(
            &state.http_client,
            &jev,
            &key,
            &ai_corrections,
            None,
        )
        .await
        {
            let removed = profile_service::update_profile_and_schedule(state, |profile| {
                crate::services::jev_review::remove_invalid_ai_rules(profile, &invalid)
            });
            update_validation_timestamp(state);
            log::info!("Jev correction review completed: removed={}", removed);
            return Ok(removed);
        }
        log::debug!("Jev correction review unavailable; using configured LLM reviewer");
        crate::services::llm_client::emit_api_warning(
            app_handle,
            "Jev 纠错审核不可用，已改用配置的语言模型。请检查决策模型的 API 配置或网络后重试。",
            None,
        );
    }

    let config = state.llm_provider_config();
    let endpoint = if config.validation_use_separate_model {
        llm_provider::validation_endpoint_for_config(&config)
    } else {
        llm_provider::endpoint_for_config(&config)
    };
    let manual_api_key = llm_provider::load_api_key_for_provider(app_handle, &endpoint.provider);
    let api_key = codex_oauth_service::resolve_api_key_for_provider_with_auth_mode(
        app_handle,
        state,
        &endpoint.provider,
        &manual_api_key,
        config.openai_auth_mode,
        config.xai_auth_mode,
    )
    .await?;
    if api_key.is_empty() {
        return Err("未配置 API Key，无法审核纠错规则".into());
    }

    let mut all_invalid: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();

    for chunk in ai_corrections.chunks(40) {
        let mut rules_text = String::new();
        for (i, (orig, corrected)) in chunk.iter().enumerate() {
            rules_text.push_str(&format!("{}. \"{}\" → \"{}\"\n", i + 1, orig, corrected));
        }

        let prompt = format!(
            "以下是语音识别自动纠错系统学到的 {} 条纠错规则。请逐条审核。\n\n\
             合理的规则：同音字/近音字纠正、专有名词大小写、常见 ASR 误识别修复\n\
             不合理的规则：语义无关的替换、对话碎片误学、过度泛化（如常见词映射到不相关的词）\n\n\
             规则列表：\n{}\n\
             以 JSON 数组输出不合理的编号，例如 [2,5,7]。如果全部合理输出 []。只输出 JSON。",
            chunk.len(),
            rules_text
        );

        let opts = LlmRequestOptions {
            auth_context: Some((app_handle, state)),
            json_output: true,
            reasoning_mode: config.polish_reasoning_mode(),
            ..Default::default()
        };

        let body = llm_client::build_llm_body(
            &endpoint,
            "你是纠错规则质量审核工具，只输出 JSON。",
            &LlmUserInput::from(prompt.as_str()),
            opts,
        );

        let raw = match llm_client::send_llm_request(
            &state.http_client,
            &endpoint,
            &api_key,
            &body,
            prompt.len(),
            None,
            opts,
        )
        .await
        {
            Ok(content) => content,
            Err(err) => {
                log::warn!("纠错审核 LLM 请求失败: {}", err);
                continue;
            }
        };

        let invalid_indices = parse_invalid_indices(raw.trim());
        for idx in invalid_indices {
            if idx >= 1 && idx <= chunk.len() {
                let (ref orig, ref corrected) = chunk[idx - 1];
                all_invalid.insert((orig.clone(), corrected.clone()));
            }
        }
    }

    if all_invalid.is_empty() {
        update_validation_timestamp(state);
        return Ok(0);
    }

    let removed = all_invalid.len() as u32;
    log::info!("LLM 审核删除 {} 条 AI 纠错规则", removed);

    profile_service::update_profile_and_schedule(state, |profile| {
        profile.correction_patterns.retain(|p| {
            p.source == CorrectionSource::User
                || !all_invalid.contains(&(p.original.clone(), p.corrected.clone()))
        });
    });
    update_validation_timestamp(state);

    Ok(removed)
}

#[tauri::command]
pub async fn validate_corrections(
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<u32, String> {
    run_correction_validation(&app_handle, state.inner()).await
}

#[tauri::command]
pub async fn set_correction_validation_config(
    state: tauri::State<'_, AppState>,
    enabled: bool,
    use_separate_model: Option<bool>,
    provider: Option<String>,
    provider_set: Option<bool>,
    model: Option<String>,
    model_set: Option<bool>,
) -> Result<(), String> {
    let normalized_provider = normalize_optional_string_update(provider);
    let normalized_model = normalize_optional_string_update(model);
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile.correction_validation_enabled = enabled;
        if let Some(sep) = use_separate_model {
            profile.llm_provider.validation_use_separate_model = sep;
        }
        if optional_field_update_requested(&normalized_provider, provider_set) {
            profile.llm_provider.validation_provider = normalized_provider.clone();
        }
        if optional_field_update_requested(&normalized_model, model_set) {
            profile.llm_provider.validation_model = normalized_model.clone();
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn remove_correction(
    state: tauri::State<'_, AppState>,
    original: String,
    corrected: String,
) -> Result<(), String> {
    profile_service::update_profile_and_schedule(state.inner(), |profile| {
        profile
            .correction_patterns
            .retain(|p| !(p.original == original && p.corrected == corrected));
    });
    Ok(())
}

fn update_validation_timestamp(state: &AppState) {
    profile_service::update_profile_and_schedule(state, |profile| {
        profile.last_correction_validation = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
    });
}

fn parse_invalid_indices(raw: &str) -> Vec<usize> {
    if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(raw) {
        return arr
            .iter()
            .filter_map(|v| {
                v.as_u64()
                    .map(|n| n as usize)
                    .or_else(|| v.as_f64().map(|n| n as usize))
            })
            .collect();
    }
    if let Ok(obj) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(map) = obj.as_object() {
            for val in map.values() {
                if let Some(arr) = val.as_array() {
                    return arr
                        .iter()
                        .filter_map(|v| {
                            v.as_u64()
                                .map(|n| n as usize)
                                .or_else(|| v.as_f64().map(|n| n as usize))
                        })
                        .collect();
                }
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod validator_tests {
    use super::*;

    #[test]
    fn validate_provider_name_rejects_empty_string() {
        let err = validate_provider_name("").expect_err("空字符串必须 Err");
        assert_eq!(err, "provider 名称不能为空");
    }

    #[test]
    fn validate_provider_name_rejects_whitespace_only() {
        let err = validate_provider_name("   ").expect_err("纯空白必须 Err");
        assert_eq!(err, "provider 名称不能为空");
    }

    #[test]
    fn validate_provider_name_accepts_exactly_128_chars() {
        let name: String = "a".repeat(128);
        let result = validate_provider_name(&name);
        assert_eq!(
            result.as_deref(),
            Ok(name.as_str()),
            "128 字符必须接受（边界含上限）"
        );
    }

    #[test]
    fn validate_provider_name_rejects_129_chars() {
        let name: String = "a".repeat(129);
        let err = validate_provider_name(&name).expect_err("129 字符必须 Err");
        assert_eq!(err, "provider 名称过长（最多 128 字符）");
    }

    #[test]
    fn validate_provider_name_trims_outer_whitespace() {
        let result = validate_provider_name("  abc  ");
        assert_eq!(result.as_deref(), Ok("abc"), "返回值必须是 trim 后的字符串");
    }

    #[test]
    fn validate_provider_name_counts_chars_not_bytes() {
        let mut name = String::with_capacity(190);
        for _ in 0..100 {
            name.push('a');
        }
        for _ in 0..30 {
            name.push('文');
        }
        assert_eq!(name.chars().count(), 130, "前置条件：130 个字符");
        let err = validate_provider_name(&name).expect_err("130 字符必须 Err");
        assert_eq!(
            err, "provider 名称过长（最多 128 字符）",
            "字符计数必须基于 chars() 而非 bytes"
        );
    }

    #[test]
    fn validate_provider_base_url_rejects_empty_string() {
        let err = validate_provider_base_url("").expect_err("空 base_url 必须 Err");
        assert_eq!(err, "base_url 不能为空");
    }

    #[test]
    fn validate_provider_base_url_rejects_whitespace_only() {
        let err = validate_provider_base_url("   ").expect_err("纯空白 base_url 必须 Err");
        assert_eq!(err, "base_url 不能为空");
    }

    #[test]
    fn validate_provider_base_url_rejects_garbage_string() {
        let err =
            validate_provider_base_url("not a url at all").expect_err("非 URL 字符串必须 Err");
        assert!(
            err.starts_with("非法 base_url: "),
            "错误必须以 \"非法 base_url: \" 开头；got {:?}",
            err
        );
    }

    #[test]
    fn validate_provider_base_url_rejects_ftp_scheme() {
        let err = validate_provider_base_url("ftp://example.com").expect_err("ftp scheme 必须 Err");
        assert!(
            err.contains("仅支持 http/https"),
            "错误必须包含\"仅支持 http/https\"；got {:?}",
            err
        );
        assert!(
            err.contains("ftp"),
            "错误必须显式提到收到的 scheme \"ftp\"；got {:?}",
            err
        );
    }

    #[test]
    fn validate_provider_base_url_rejects_file_scheme() {
        let err = validate_provider_base_url("file:///x").expect_err("file scheme 必须 Err");
        assert!(
            err.contains("file"),
            "错误必须提到 \"file\" scheme；got {:?}",
            err
        );
    }

    #[test]
    fn validate_provider_base_url_accepts_plain_http() {
        let result = validate_provider_base_url("http://example.com");
        assert_eq!(
            result.as_deref(),
            Ok("http://example.com"),
            "http URL 必须被接受且原样返回"
        );
    }

    #[test]
    fn validate_provider_base_url_strips_single_trailing_slash() {
        let result = validate_provider_base_url("https://example.com/");
        assert_eq!(
            result.as_deref(),
            Ok("https://example.com"),
            "末尾单斜杠必须被剥掉"
        );
    }

    #[test]
    fn validate_provider_base_url_strips_multiple_trailing_slashes() {
        let result = validate_provider_base_url("https://example.com///");
        assert_eq!(
            result.as_deref(),
            Ok("https://example.com"),
            "所有尾随斜杠都必须被一次剥光"
        );
    }

    #[test]
    fn validate_provider_base_url_trims_outer_whitespace_before_parse() {
        let result = validate_provider_base_url("  https://example.com  ");
        assert_eq!(
            result.as_deref(),
            Ok("https://example.com"),
            "外层空白必须先 trim 再 parse"
        );
    }

    #[test]
    fn validate_provider_model_rejects_empty_string() {
        let err = validate_provider_model("").expect_err("空 model 必须 Err");
        assert_eq!(err, "model 不能为空");
    }

    #[test]
    fn validate_provider_model_rejects_whitespace_only() {
        let err = validate_provider_model("   ").expect_err("纯空白 model 必须 Err");
        assert_eq!(err, "model 不能为空");
    }

    #[test]
    fn validate_provider_model_trims_outer_whitespace() {
        let result = validate_provider_model("  gpt-4  ");
        assert_eq!(
            result.as_deref(),
            Ok("gpt-4"),
            "返回值必须是 trim 后的字符串"
        );
    }

    #[test]
    fn llm_config_update_rejects_invalid_custom_endpoint_base_url() {
        let err = normalize_llm_config_update_fields(
            true,
            Some("ftp://example.com".to_string()),
            Some("model".to_string()),
        )
        .expect_err("自定义 endpoint 编辑必须复用 base_url 校验");

        assert!(
            err.contains("仅支持 http/https"),
            "错误必须来自统一 base_url 校验；got {err:?}"
        );
    }

    #[test]
    fn llm_config_update_normalizes_custom_endpoint_base_url() {
        let (base_url, model) = normalize_llm_config_update_fields(
            true,
            Some(" https://example.com/// ".to_string()),
            Some(" model ".to_string()),
        )
        .expect("合法自定义 endpoint 字段必须通过");

        assert_eq!(base_url.as_deref(), Some("https://example.com"));
        assert_eq!(model.as_deref(), Some("model"));
    }

    #[test]
    fn llm_config_update_keeps_blank_fields_as_none() {
        let (base_url, model) = normalize_llm_config_update_fields(
            true,
            Some("   ".to_string()),
            Some("   ".to_string()),
        )
        .expect("空白可选字段应视为未提供");

        assert_eq!(base_url, None);
        assert_eq!(model, None);
    }

    #[test]
    fn optional_field_update_requires_set_flag_for_explicit_clear() {
        let no_value: Option<String> = None;
        let value = Some("provider".to_string());

        assert!(!optional_field_update_requested(&no_value, None));
        assert!(optional_field_update_requested(&value, None));
        assert!(optional_field_update_requested(&no_value, Some(true)));
        assert!(!optional_field_update_requested(&value, Some(false)));
    }

    #[test]
    fn optional_string_update_trims_and_treats_blank_as_clear_value() {
        assert_eq!(
            normalize_optional_string_update(Some(" openai ".to_string())).as_deref(),
            Some("openai")
        );
        assert_eq!(
            normalize_optional_string_update(Some("   ".to_string())),
            None
        );
        assert_eq!(normalize_optional_string_update(None), None);
    }

    #[test]
    fn profile_export_path_appends_json_extension_when_missing() {
        let path = normalize_profile_export_path(std::path::PathBuf::from("profile-backup"));

        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("profile-backup.json")
        );
    }

    #[test]
    fn profile_export_path_keeps_existing_extension() {
        let path = normalize_profile_export_path(std::path::PathBuf::from("profile-backup.txt"));

        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("profile-backup.txt")
        );
    }
}
