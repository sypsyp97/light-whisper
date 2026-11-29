// These checks bind the shared, behavior-tested formatter to both desktop owners.
// The owners need an AppHandle, native audio, and clipboard access at runtime.
const FORMAT: &str = "prepare_dictation_text(";
const POLISH: &str = "polish_text_with_overrides_detailed(";

#[test]
fn only_normal_final_dictation_prepares_input_before_its_polish_decision() {
    let source = include_str!("../src/services/audio_service/finalize.rs");
    let finalize = source
        .split("pub async fn finalize_recording(")
        .nth(1)
        .unwrap()
        .split("pub async fn discard_recording(")
        .next()
        .unwrap();
    let (other_modes, dictation) = finalize.split_once("let original = text.clone();").unwrap();
    assert!(!other_modes.contains(FORMAT));
    let format = dictation
        .find(FORMAT)
        .expect("normal dictation must prepare final ASR text");
    let compact: String = dictation.chars().filter(|c| !c.is_whitespace()).collect();
    let (before_result, after_result) = compact.split_once("matchpolish_result{").unwrap();
    assert!(before_result.contains("polish_text_with_overrides_detailed(state.inner(),&prepared,"));
    let (fallbacks, after_fallbacks) = after_result.split_once("letpolished=").unwrap();
    for branch in fallbacks.split("Err(").skip(1) {
        assert!(
            branch.contains("prepared.to_string()"),
            "polish failure or cancellation lost the prepared text"
        );
    }
    assert!(after_fallbacks.starts_with("text!=prepared;"));
    assert!(after_fallbacks.contains("&text,&original,duration_sec,polished,"));
    assert!(after_fallbacks.contains(".persist(&app_handle,\"success\",&text,&original,"));
    assert!(format < dictation.find(POLISH).unwrap());
}

#[test]
fn history_reprocessing_prepares_input_after_asr_before_its_polish_decision() {
    let source = include_str!("../src/commands/history.rs");
    let reprocess = source
        .split("async fn reprocess_stored_history(")
        .nth(1)
        .unwrap()
        .split("#[tauri::command]")
        .next()
        .unwrap();
    let format = reprocess
        .find(FORMAT)
        .expect("history reprocessing must prepare final ASR text");
    assert!(reprocess.find("transcribe_saved_audio(").unwrap() < format);
    assert!(format < reprocess.find(POLISH).unwrap());
    let compact: String = reprocess.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(compact.contains("polish_text_with_overrides_detailed(state,&prepared,"));
    assert!(compact.contains("text:polish_outcome.text,original_text,"));
}
