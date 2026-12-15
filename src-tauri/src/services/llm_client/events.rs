use serde_json::{json, Value};
use tauri::{Emitter, Manager};

use crate::state::AppState;

fn with_session(mut payload: Value, session_id: Option<u64>) -> Value {
    if let Some(session_id) = session_id {
        payload["sessionId"] = json!(session_id);
    }
    payload
}

fn mark_warning(app_handle: &tauri::AppHandle, session_id: Option<u64>) {
    if let (Some(state), Some(session_id)) = (app_handle.try_state::<AppState>(), session_id) {
        state.ui.mark_api_warning(session_id);
    }
}

pub(crate) fn emit_api_warning(
    app_handle: &tauri::AppHandle,
    message: &str,
    session_id: Option<u64>,
) {
    mark_warning(app_handle, session_id);
    let _ = app_handle.emit(
        "api-warning",
        with_session(json!({ "message": message }), session_id),
    );
}

pub(crate) fn build_stream_event_payload(
    session_id: Option<u64>,
    chunk: Option<&str>,
    tokens: usize,
) -> Value {
    let mut payload = json!({ "status": "streaming" });
    if let Some(chunk) = chunk {
        payload["chunk"] = json!(chunk);
    }
    if tokens > 0 {
        payload["tokens"] = json!(tokens);
    }
    with_session(payload, session_id)
}

pub(crate) fn emit_stream_event(
    app_handle: Option<&tauri::AppHandle>,
    event_name: Option<&str>,
    session_id: Option<u64>,
    chunk: Option<&str>,
    tokens: usize,
) {
    let (Some(app_handle), Some(event_name)) = (app_handle, event_name) else {
        return;
    };
    if event_name == "ai-polish-status" && (chunk.is_some() || tokens > 0) {
        if let Some(session_id) = session_id {
            app_handle
                .state::<AppState>()
                .mark_ai_polish_stream_started(session_id);
        }
    }
    let _ = app_handle.emit(
        event_name,
        build_stream_event_payload(session_id, chunk, tokens),
    );
}

pub(crate) fn build_stream_error_payload(session_id: Option<u64>, message: &str) -> Value {
    with_session(json!({ "status": "error", "message": message }), session_id)
}

pub(crate) fn emit_stream_error_event(
    app_handle: Option<&tauri::AppHandle>,
    event_name: Option<&str>,
    session_id: Option<u64>,
    message: &str,
) {
    let (Some(app_handle), Some(event_name)) = (app_handle, event_name) else {
        return;
    };
    if event_name == "ai-polish-status" {
        mark_warning(app_handle, session_id);
    }
    let _ = app_handle.emit(event_name, build_stream_error_payload(session_id, message));
}

fn url_citation_payload(value: &Value) -> Option<Value> {
    if value["type"].as_str() != Some("url_citation") {
        return None;
    }
    let url = value["url"].as_str()?.trim();
    if url.is_empty() {
        return None;
    }
    let title = value["title"]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(url);
    Some(json!({ "title": title, "url": url }))
}

pub(crate) fn collect_url_citation_payloads(value: &Value, citations: &mut Vec<Value>) {
    if let Some(citation) = url_citation_payload(value) {
        if !citations
            .iter()
            .any(|existing| existing["url"] == citation["url"])
        {
            citations.push(citation);
        }
    }
    match value {
        Value::Array(items) => items
            .iter()
            .for_each(|i| collect_url_citation_payloads(i, citations)),
        Value::Object(map) => map
            .values()
            .for_each(|i| collect_url_citation_payloads(i, citations)),
        _ => {}
    }
}

pub(crate) fn emit_stream_citations(
    app_handle: Option<&tauri::AppHandle>,
    event_name: Option<&str>,
    session_id: Option<u64>,
    value: &Value,
) {
    let (Some(app_handle), Some(event_name)) = (app_handle, event_name) else {
        return;
    };
    let mut citations = Vec::new();
    collect_url_citation_payloads(value, &mut citations);
    for source in citations {
        let payload = with_session(
            json!({ "status": "citation", "source": source }),
            session_id,
        );
        let _ = app_handle.emit(event_name, payload);
    }
}
