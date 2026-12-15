use std::time::Instant;

use tauri::Emitter;

use crate::services::{
    ai_polish_service, alibaba_asr_service, funasr_service, glm_asr_service, history_service,
};
use crate::state::AppState;
use crate::utils::{foreground, paths};

fn emit_history_updated(app_handle: &tauri::AppHandle, id: Option<i64>) {
    let _ = app_handle.emit("history-updated", serde_json::json!({ "id": id }));
}

#[tauri::command]
pub async fn list_transcription_history(
    filter: history_service::HistoryQuery,
) -> Result<history_service::HistoryPage, String> {
    history_service::list(filter).await
}

#[tauri::command]
pub async fn get_transcription_history_stats() -> Result<history_service::HistoryStats, String> {
    history_service::stats().await
}

#[tauri::command]
pub async fn delete_transcription_history(
    app_handle: tauri::AppHandle,
    id: i64,
) -> Result<bool, String> {
    let removed = history_service::delete(id).await?;
    if removed {
        emit_history_updated(&app_handle, Some(id));
    }
    Ok(removed)
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

fn export_markdown(records: &[history_service::HistoryRecord]) -> String {
    use std::fmt::Write;
    let mut out = String::from("# 轻语 Whisper 转写历史\n\n");
    for r in records {
        let ts = chrono::DateTime::from_timestamp_millis(r.created_at)
            .map(|v| {
                v.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_else(|| r.created_at.to_string());
        let _ = writeln!(out, "## {ts} · {}\n", r.mode);
        if let Some(p) = r.app_process.as_deref() {
            let _ = writeln!(out, "- 应用：{p}");
        }
        let _ = writeln!(out, "- 状态：{}\n- 引擎：{}", r.status, r.engine);
        if let (Some(p), Some(m)) = (r.provider.as_deref(), r.model.as_deref()) {
            let _ = writeln!(out, "- 处理模型：{p} / {m}");
        }
        if let Some(ms) = r.total_ms {
            let _ = writeln!(out, "- 总耗时：{ms} ms");
        }
        out.push('\n');
        let src = r
            .source_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(src) = src {
            if !r.original_text.trim().is_empty() {
                let _ = write!(out, "**原始 ASR**\n\n{}\n\n", r.original_text);
            }
            let _ = write!(out, "**编辑原文**\n\n{src}\n\n**编辑结果**\n\n");
        } else if !r.original_text.trim().is_empty() && r.original_text != r.text {
            let _ = write!(
                out,
                "**原始 ASR**\n\n{}\n\n**最终文本**\n\n",
                r.original_text
            );
        }
        out.push_str(if r.text.trim().is_empty() {
            r.error.as_deref().unwrap_or("无文本结果")
        } else {
            &r.text
        });
        out.push_str("\n\n---\n\n");
    }
    out
}

#[tauri::command]
pub async fn export_transcription_history(
    window: tauri::WebviewWindow,
    format: String,
) -> Result<Option<String>, String> {
    let records = history_service::all_records().await?;
    let (ext, label, data) = match format.trim().to_ascii_lowercase().as_str() {
        "markdown" | "md" => ("md", "Markdown", export_markdown(&records).into_bytes()),
        "json" => (
            "json",
            "JSON",
            serde_json::to_vec_pretty(&records).map_err(|e| format!("序列化历史失败: {e}"))?,
        ),
        _ => return Err("历史导出格式仅支持 JSON 或 Markdown".into()),
    };
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .add_filter(label, &[ext])
        .set_file_name(format!("light-whisper-history.{ext}"));
    if let Some(dir) = dirs::download_dir() {
        dialog = dialog.set_directory(dir);
    }
    let Some(path) = dialog.save_file().await else {
        return Ok(None);
    };
    tokio::fs::write(path.path(), data)
        .await
        .map_err(|e| format!("写入历史导出文件失败: {e}"))?;
    Ok(Some(paths::strip_win_prefix(path.path())))
}

async fn transcribe_saved_audio(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    audio_file: &str,
) -> Result<funasr_service::TranscriptionResult, String> {
    let audio = history_service::read_audio(audio_file).await?;
    let result = match paths::read_engine_config().as_str() {
        "alibaba-asr" => alibaba_asr_service::transcribe(state, audio).await,
        "glm-asr" => glm_asr_service::transcribe(state, audio).await,
        _ => funasr_service::transcribe(state, audio, app_handle).await,
    }
    .map_err(|e| format!("重新识别失败: {e}"))?;
    if result.success {
        Ok(result)
    } else {
        Err(result.error.unwrap_or_else(|| "重新识别失败".into()))
    }
}

fn ensure_reprocessable_workflow(workflow: &str) -> Result<(), String> {
    if workflow == "dictation" {
        Ok(())
    } else {
        Err("助手和编辑历史不能按普通听写重新处理".into())
    }
}

async fn reprocess_stored_history(
    app_handle: &tauri::AppHandle,
    state: &AppState,
    stored: history_service::StoredHistoryRecord,
    kind: &str,
) -> Result<history_service::HistoryRecord, String> {
    ensure_reprocessable_workflow(&stored.record.workflow)?;
    let started = Instant::now();
    let (mut asr_ms, mut language) = (None, stored.record.language.clone());
    let original_text = if kind == "asr" {
        let audio_file = stored
            .audio_file
            .as_deref()
            .ok_or_else(|| "这条记录没有保存音频，无法重新识别".to_string())?;
        let asr_started = Instant::now();
        let res = transcribe_saved_audio(app_handle, state, audio_file).await?;
        asr_ms = Some(elapsed_ms(asr_started));
        language = res.language;
        res.text.trim().to_string()
    } else {
        let src = if !stored.record.original_text.trim().is_empty() {
            &stored.record.original_text
        } else {
            &stored.record.text
        };
        src.trim().to_string()
    };
    if original_text.is_empty() {
        return Err("这条记录没有可重新处理的文本".into());
    }
    let process_name = stored.record.app_process.as_deref().unwrap_or_default();
    let window_title = stored
        .record
        .app_window_title
        .as_deref()
        .unwrap_or_default();
    let (resolved, format_numbers, retention_days) = state.with_profile(|p| {
        (
            p.resolve_app_profile(process_name, window_title),
            p.local_number_formatting,
            p.history_settings.retention_days,
        )
    });
    let prepared =
        crate::services::prepare_local_dictation(app_handle, state, &original_text, format_numbers)
            .await;
    let polish_started = Instant::now();
    let polish_outcome = ai_polish_service::polish_text_with_overrides_detailed(
        state,
        &prepared,
        app_handle,
        0,
        ai_polish_service::PolishOverrides {
            ai_polish_enabled: if kind == "polish" {
                Some(true)
            } else {
                resolved.ai_polish_enabled
            },
            translation_target: resolved.translation_target.clone(),
            custom_prompt: resolved.custom_prompt.clone(),
            screen_context_enabled: Some(false),
            screen_context_explicit: false,
            screen_context_foreground: None,
            app_context: foreground::prompt_context_from_parts(process_name, window_title),
            emit_status: false,
            learn_from_result: false,
            allow_jev_gate: false,
            require_execution: kind == "polish",
        },
    )
    .await
    .map_err(|e| format!("重新润色失败: {e}"))?;
    let new_id = history_service::insert(
        history_service::HistoryDraft {
            session_id: stored.record.session_id,
            mode: stored.record.mode.clone(),
            workflow: "dictation".into(),
            status: "success".into(),
            text: polish_outcome.text,
            original_text,
            source_text: None,
            duration_sec: stored.record.duration_sec,
            language,
            engine: if kind == "asr" {
                paths::read_engine_config()
            } else {
                stored.record.engine.clone()
            },
            provider: polish_outcome.provider,
            model: polish_outcome.model,
            app_process: stored.record.app_process.clone(),
            app_window_title: stored.record.app_window_title.clone(),
            app_rule_name: resolved.rule_name,
            audio_file: stored.audio_file,
            asr_ms,
            polish_ms: polish_outcome.executed.then(|| elapsed_ms(polish_started)),
            total_ms: Some(elapsed_ms(started)),
            error: None,
            reprocessed_from_id: Some(stored.record.id),
        },
        retention_days,
    )
    .await?;
    history_service::get(new_id)
        .await?
        .map(|s| s.record)
        .ok_or_else(|| "重新处理完成，但无法读取新历史记录".to_string())
}

#[tauri::command]
pub async fn reprocess_transcription_history(
    app_handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: i64,
    kind: String,
) -> Result<history_service::HistoryRecord, String> {
    let kind = kind.trim().to_ascii_lowercase();
    if kind != "polish" && kind != "asr" {
        return Err("重新处理方式仅支持 polish 或 asr".into());
    }
    let stored = history_service::get_for_reprocess(id)
        .await?
        .ok_or_else(|| "找不到要重新处理的历史记录".to_string())?;
    let leased_audio = stored.audio_file.clone();
    let result = reprocess_stored_history(&app_handle, state.inner(), stored, &kind).await;
    if let Some(audio_file) = leased_audio {
        if let Err(e) = history_service::release_audio_lease(audio_file).await {
            log::warn!("释放历史重处理音频租约失败: {e}");
        }
    }
    if let Ok(record) = result.as_ref() {
        emit_history_updated(&app_handle, Some(record.id));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{ensure_reprocessable_workflow, export_markdown};
    use crate::services::history_service::HistoryRecord;

    #[test]
    fn only_plain_dictation_history_can_be_reprocessed() {
        assert!(ensure_reprocessable_workflow("dictation").is_ok());
        assert!(ensure_reprocessable_workflow("assistant").is_err());
        assert!(ensure_reprocessable_workflow("edit").is_err());
    }

    #[test]
    fn edit_export_keeps_instruction_source_and_actual_model_separate() {
        let output = export_markdown(&[HistoryRecord {
            id: 1,
            session_id: 2,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            mode: "dictation".into(),
            workflow: "edit".into(),
            status: "success".into(),
            text: "这个方案目前还不够理想。".into(),
            original_text: "把它写得更礼貌".into(),
            source_text: Some("这个方案不行。".into()),
            duration_sec: Some(1.2),
            language: Some("zh".into()),
            engine: "sensevoice".into(),
            provider: Some("openai".into()),
            model: Some("gpt-test".into()),
            app_process: Some("Code.exe".into()),
            app_window_title: None,
            app_rule_name: None,
            audio_available: false,
            asr_ms: Some(100),
            polish_ms: Some(200),
            total_ms: Some(300),
            error: None,
            reprocessed_from_id: None,
        }]);

        assert!(output.contains("- 处理模型：openai / gpt-test"));
        assert!(output.contains("**原始 ASR**\n\n把它写得更礼貌"));
        assert!(output.contains("**编辑原文**\n\n这个方案不行。"));
        assert!(output.contains("**编辑结果**\n\n这个方案目前还不够理想。"));
    }
}
