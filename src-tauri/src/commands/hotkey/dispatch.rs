use crate::commands::audio::{
    start_recording_with_start_owner, stop_recording_inner, RECORDING_ALREADY_ACTIVE_ERROR,
    RECORDING_NOT_READY_ERROR, RECORDING_START_CANCELLED_ERROR,
};
use crate::state::{AppState, RecordingSlot, RecordingTrigger};
use crate::utils::AppError;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::Manager;

use super::{
    emit_recording_error, hotkey_configuration_lock, hotkey_gate_is_current, is_toggle_mode,
    now_unix_ms, reset_hotkey_event_gate, update_hotkey_diagnostic_for_trigger, HotkeyEventGate,
    HOTKEY_REPRESS_DEBOUNCE_MS,
};

pub(super) fn is_ignorable_start_audio_error(message: &str) -> bool {
    matches!(
        message,
        RECORDING_NOT_READY_ERROR
            | RECORDING_ALREADY_ACTIVE_ERROR
            | RECORDING_START_CANCELLED_ERROR
    )
}

fn fail_start_owner(gate: &HotkeyEventGate, generation: u64) {
    let _transition = gate.transition.lock();
    if gate.start_owner.fail(generation) {
        reset_hotkey_event_gate(gate);
    }
}

fn record_error_diagnostic(
    app_handle: &tauri::AppHandle,
    trigger: RecordingTrigger,
    message: &str,
) {
    update_hotkey_diagnostic_for_trigger(app_handle, trigger, |diagnostic| {
        diagnostic.last_error = Some(message.to_string());
        diagnostic.last_event = Some("error".to_string());
        diagnostic.last_event_at_ms = Some(now_unix_ms());
    });
}

fn record_key_diagnostic(
    app_handle: &tauri::AppHandle,
    trigger: RecordingTrigger,
    pressed: bool,
    now_ms: u64,
) {
    update_hotkey_diagnostic_for_trigger(app_handle, trigger, |diagnostic| {
        diagnostic.is_pressed = pressed;
        diagnostic.last_error = None;
        diagnostic.last_event = Some(if pressed { "pressed" } else { "released" }.to_string());
        diagnostic.last_event_at_ms = Some(now_ms);
        if pressed {
            diagnostic.last_pressed_at_ms = Some(now_ms);
        } else {
            diagnostic.last_released_at_ms = Some(now_ms);
        }
    });
}

fn begin_hotkey_press(
    app_handle: &tauri::AppHandle,
    gate: &Arc<HotkeyEventGate>,
    trigger: RecordingTrigger,
    shortcut_label: &str,
    now_ms: u64,
) {
    record_key_diagnostic(app_handle, trigger, true, now_ms);
    let generation = gate.start_owner.begin();
    handle_hotkey_start(
        app_handle.clone(),
        shortcut_label.to_string(),
        trigger,
        gate.clone(),
        generation,
    );
}

fn finish_hotkey_release(
    app_handle: &tauri::AppHandle,
    gate: &Arc<HotkeyEventGate>,
    trigger: RecordingTrigger,
    shortcut_label: &str,
    now_ms: u64,
) {
    gate.last_release_ms.store(now_ms, Ordering::Release);
    record_key_diagnostic(app_handle, trigger, false, now_ms);
    if let Some(session_id) = gate.start_owner.release() {
        handle_hotkey_stop(
            app_handle.clone(),
            shortcut_label.to_string(),
            trigger,
            session_id,
        );
    }
}

pub(super) fn handle_hotkey_start(
    app_handle: tauri::AppHandle,
    shortcut_label: String,
    trigger: RecordingTrigger,
    gate: Arc<HotkeyEventGate>,
    generation: u64,
) {
    tauri::async_runtime::spawn(async move {
        let state = app_handle.state::<AppState>();
        let grab_handle =
            tokio::task::spawn_blocking(crate::commands::clipboard::grab_selected_text);

        match start_recording_with_start_owner(
            app_handle.clone(),
            state.inner(),
            trigger,
            Some(grab_handle),
            Some((gate.start_owner.clone(), generation)),
        )
        .await
        {
            Ok(session_id) => log::info!(
                "热键 {} 触发录音开始 (session {}, mode={})",
                shortcut_label,
                session_id,
                trigger.mode().as_str()
            ),
            Err(AppError::Audio(message)) if is_ignorable_start_audio_error(&message) => {
                fail_start_owner(&gate, generation);
                log::debug!("忽略热键 {} 的开始请求: {}", shortcut_label, message);
            }
            Err(err) => {
                fail_start_owner(&gate, generation);
                let is_audio = matches!(&err, AppError::Audio(_));
                let message = match err {
                    AppError::Audio(message) => message,
                    other => other.to_string(),
                };
                log::warn!("热键 {} 开始录音失败: {}", shortcut_label, message);
                record_error_diagnostic(&app_handle, trigger, &message);
                if !is_audio {
                    emit_recording_error(&app_handle, &message);
                }
            }
        }
    });
}

pub(super) fn handle_hotkey_stop(
    app_handle: tauri::AppHandle,
    shortcut_label: String,
    trigger: RecordingTrigger,
    expected_session_id: u64,
) {
    tauri::async_runtime::spawn(async move {
        let state = app_handle.state::<AppState>();
        match stop_recording_inner(
            app_handle.clone(),
            state.inner(),
            Some((expected_session_id, trigger)),
        )
        .await
        {
            Ok(Some(session_id)) => log::info!(
                "热键 {} 触发录音停止 (session {}, mode={})",
                shortcut_label,
                session_id,
                trigger.mode().as_str()
            ),
            Ok(None) => log::debug!("忽略热键 {} 的停止请求：当前没有活跃录音", shortcut_label),
            Err(err) => {
                let message = err.to_string();
                log::warn!("热键 {} 停止录音失败: {}", shortcut_label, message);
                record_error_diagnostic(&app_handle, trigger, &message);
                emit_recording_error(&app_handle, &message);
            }
        }
    });
}

pub(super) fn dispatch_hotkey_press(
    app_handle: &tauri::AppHandle,
    gate: &Arc<HotkeyEventGate>,
    trigger: RecordingTrigger,
    pressed_log: &str,
    shortcut_label: &str,
) {
    let _configuration = hotkey_configuration_lock().lock();
    let _transition = gate.transition.lock();
    if !gate.registered.load(Ordering::Acquire) || !hotkey_gate_is_current(trigger, gate) {
        return;
    }
    let active_trigger = app_handle
        .state::<AppState>()
        .recording
        .recording
        .lock()
        .as_ref()
        .map(RecordingSlot::trigger);
    let allow_toggle_stop = is_toggle_mode()
        && gate.toggle_active.load(Ordering::Acquire)
        && active_trigger == Some(trigger);

    if active_trigger.is_some() && !allow_toggle_stop {
        log::debug!(
            "忽略热键 {} 的按下：已有录音进行中 (active trigger={:?}, request trigger={:?})",
            shortcut_label,
            active_trigger,
            trigger
        );
        return;
    }

    let now_ms = now_unix_ms();
    if is_toggle_mode() {
        if gate.toggle_active.load(Ordering::Acquire) {
            gate.toggle_active.store(false, Ordering::Release);
            gate.is_pressed.store(false, Ordering::Release);
            log::info!("切换模式：再次按下 {}，停止录音", shortcut_label);
            finish_hotkey_release(app_handle, gate, trigger, shortcut_label, now_ms);
        } else if now_ms.saturating_sub(gate.last_release_ms.load(Ordering::Acquire))
            >= HOTKEY_REPRESS_DEBOUNCE_MS
        {
            gate.toggle_active.store(true, Ordering::Release);
            gate.is_pressed.store(true, Ordering::Release);
            log::info!("切换模式：{}", pressed_log);
            begin_hotkey_press(app_handle, gate, trigger, shortcut_label, now_ms);
        }
        return;
    }

    let elapsed = now_ms.saturating_sub(gate.last_release_ms.load(Ordering::Acquire));
    if elapsed < HOTKEY_REPRESS_DEBOUNCE_MS {
        log::debug!(
            "忽略热键 {} 的按下抖动（距离上次松开 {}ms）",
            shortcut_label,
            elapsed
        );
        return;
    }

    if gate
        .is_pressed
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_ok()
    {
        log::info!("{}", pressed_log);
        begin_hotkey_press(app_handle, gate, trigger, shortcut_label, now_ms);
    }
}

pub(super) fn dispatch_hotkey_release(
    app_handle: &tauri::AppHandle,
    gate: &Arc<HotkeyEventGate>,
    trigger: RecordingTrigger,
    released_log: &str,
    shortcut_label: &str,
) {
    let _configuration = hotkey_configuration_lock().lock();
    let _transition = gate.transition.lock();

    if !is_toggle_mode() && gate.is_pressed.swap(false, Ordering::AcqRel) {
        log::info!("{}", released_log);
        finish_hotkey_release(app_handle, gate, trigger, shortcut_label, now_unix_ms());
    }
}
