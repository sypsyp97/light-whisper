import { invoke } from "@tauri-apps/api/core";
import i18n from "@/i18n";
import { disable as disableAutostart, enable as enableAutostart, isEnabled as isAutostartEnabled } from "@tauri-apps/plugin-autostart";
import type {
  ApiFormat, ContextMode, AppProfileRule, AppUpdateInfo, AiModelListPayload, FunASRStatus, HotkeyDiagnostic,
  InputDeviceListPayload, JevProvider, JevConnection, JevFeatures, LlmReasoningMode, LlmReasoningSupport,
  GrokBuildOauthDeviceCodeChallenge, GrokBuildOauthStatus, OpenaiAuthMode, OpenaiCodexOauthDeviceCodeChallenge,
  OpenaiCodexOauthStatus, XaiAuthMode, PersistentHistoryFilter, PersistentHistoryPage, PersistentHistoryRecord,
  PersistentHistoryStats, PolishStructureLevel, UserProfile, WebSearchProvider,
} from "@/types";
import type { RecordingSnapshot } from "@/types/generated/ipc";

type InvokeArgs = Record<string, unknown>;

export interface ModelConnectionRequest {
  target: "decision" | "polish" | "assistant" | "selection" | "vision" | "validation" | "asr";
  provider?: string;
  baseUrl?: string;
  model?: string;
  apiKey?: string;
  reasoningMode?: LlmReasoningMode;
  openaiAuthMode?: OpenaiAuthMode;
  xaiAuthMode?: XaiAuthMode;
  engine?: string;
}
export interface ModelConnectionResult { model: string; elapsedMs: number; }
export interface AssistantConversationTurn { role: "user" | "assistant"; content: string; }
export interface ProfileSaveStatus { revision: number; state: "saved" | "saving" | "error"; }
export interface SelectionOverlayState { version: number; text: string; characterCount: number; }
export interface AlibabaAsrConfig { region: string; url: string; model: string; models: readonly string[]; }
export interface AlibabaModelsPayload { warning?: string; models: string[]; source: "live" | "fallback"; }
export interface ModelsDirUpdateResult { message: string; runtimeWarning: string | null; }
export type { RecordingOutcomeKind, RecordingSnapshot } from "@/types/generated/ipc";

export class IpcError extends Error {
  readonly code: string;
  readonly category: string;
  readonly details: unknown;
  constructor(message: string, code: string, category: string, details?: unknown) {
    super(message);
    this.name = "IpcError";
    this.code = code;
    this.category = category;
    this.details = details;
  }
}

function normalizeInvokeError(command: string, err: unknown): Error {
  if (err instanceof Error) return err;
  if (typeof err === "string" && err.trim()) return new Error(err);
  if (typeof err === "object" && err !== null) {
    const message = Reflect.get(err, "message");
    if (typeof message === "string" && message.trim()) {
      const code = Reflect.get(err, "code");
      const category = Reflect.get(err, "category");
      if (typeof code === "string" && code.trim() && typeof category === "string" && category.trim()) {
        return new IpcError(message, code, category, Reflect.get(err, "details"));
      }
      return new Error(message);
    }
    const error = Reflect.get(err, "error");
    if (typeof error === "string" && error.trim()) return new Error(error);
    try { return new Error(JSON.stringify(err)); } catch { void 0; }
  }
  return new Error(i18n.t("toast.invokeFailed", { command }));
}

const cmd = <T>(command: string, args?: InvokeArgs): Promise<T> =>
  (args ? invoke<T>(command, args) : invoke<T>(command)).catch((err) => { throw normalizeInvokeError(command, err); });
const noArg = <T = string>(command: string) => () => cmd<T>(command);
const opt = (key: string, val: unknown): InvokeArgs | undefined => (val === undefined ? undefined : { [key]: val });

export const testModelConnection = (request: ModelConnectionRequest) => cmd<ModelConnectionResult>("test_model_connection", { request });
export const startFunASR = noArg<string>("start_funasr");
export const cancelDictationPolish = (sessionId: number) => cmd<boolean>("cancel_dictation_polish", { sessionId });
export const checkAppUpdate = noArg<AppUpdateInfo>("check_app_update");
export const openAppReleasePage = (url?: string | null) => cmd<string>("open_app_release_page", { url: url ?? null });
export const checkFunASRStatus = noArg<FunASRStatus>("check_funasr_status");
export const downloadModels = (requestId?: string) => cmd<string>("download_models", opt("requestId", requestId));
export const cancelModelDownload = (requestId?: string) => cmd<string>("cancel_model_download", opt("requestId", requestId));
export const restartFunASR = noArg<string>("restart_funasr");
export const getEngine = noArg<string>("get_engine");
export const setEngine = (engine: string) => cmd<string>("set_engine", { engine });
export const getGpuIdleSeconds = (includeDisabled = false) => cmd<number>("get_gpu_idle_seconds", includeDisabled ? { includeDisabled } : undefined);
export const setGpuIdleSeconds = (seconds: number, timeoutSeconds?: number) => cmd<number>("set_gpu_idle_seconds", timeoutSeconds === undefined ? { seconds } : { seconds, timeoutSeconds });
export const getAudioProcessingEnabled = noArg<boolean>("get_audio_processing_enabled");
export const setAudioProcessingEnabled = (enabled: boolean) => cmd<boolean>("set_audio_processing_enabled", { enabled });
export const copyToClipboard = (text: string) => cmd<string>("copy_to_clipboard", { text });
export const pasteText = (text: string, method?: "sendInput" | "clipboard") => cmd<string>("paste_text", { text, method });
export const hideMainWindow = noArg<string>("hide_main_window");
export const hideSubtitleWindow = noArg<string>("hide_subtitle_window");
export const getOpenaiCodexOauthStatus = noArg<OpenaiCodexOauthStatus>("get_openai_codex_oauth_status");
export const loginOpenaiCodexOauth = (clientId?: string, newAccount = false) => cmd<OpenaiCodexOauthStatus>("login_openai_codex_oauth", { clientId: clientId ?? null, newAccount });
export const removeChatgptAccount = (clientId: string) => cmd<OpenaiCodexOauthStatus>("remove_chatgpt_account", { clientId });
export const startOpenaiCodexOauthDeviceCode = noArg<OpenaiCodexOauthDeviceCodeChallenge>("start_openai_codex_oauth_device_code");
export const completeOpenaiCodexOauthDeviceCode = (challenge: OpenaiCodexOauthDeviceCodeChallenge) => cmd<OpenaiCodexOauthStatus>("complete_openai_codex_oauth_device_code", { challenge });
export const logoutOpenaiCodexOauth = noArg<void>("logout_openai_codex_oauth");
export const getGrokBuildOauthStatus = noArg<GrokBuildOauthStatus>("get_grok_build_oauth_status");
export const loginGrokBuildOauth = noArg<GrokBuildOauthStatus>("login_grok_build_oauth");
export const startGrokBuildOauthDeviceCode = noArg<GrokBuildOauthDeviceCodeChallenge>("start_grok_build_oauth_device_code");
export const completeGrokBuildOauthDeviceCode = (challenge: GrokBuildOauthDeviceCodeChallenge) => cmd<GrokBuildOauthStatus>("complete_grok_build_oauth_device_code", { challenge });
export const logoutGrokBuildOauth = noArg<void>("logout_grok_build_oauth");
export const registerCustomHotkey = (shortcut: string) => cmd<string>("register_custom_hotkey", { shortcut });
export const startRecording = noArg<number>("start_recording");
export const stopRecording = noArg<void>("stop_recording");
export const getRecordingSnapshot = noArg<RecordingSnapshot | null>("get_recording_snapshot");
export const testMicrophone = noArg<string>("test_microphone");
export const listInputDevices = noArg<InputDeviceListPayload>("list_input_devices");
export const startMicrophoneLevelMonitor = noArg<string>("start_microphone_level_monitor");
export const stopMicrophoneLevelMonitor = noArg<void>("stop_microphone_level_monitor");
export const setInputDevice = (name?: string | null) => cmd<void>("set_input_device", { name: name ?? null });
export const setInputMethodCommand = (method: string) => cmd<void>("set_input_method", { method });
export const setLocalNumberFormatting = (enabled: boolean) => cmd<void>("set_local_number_formatting", { enabled });
export const localNumberModel = (download: boolean) => cmd<boolean | null>("local_number_model", { download });
export const setSoundEnabled = (enabled: boolean) => cmd<void>("set_sound_enabled", { enabled });
export const setAiPolishConfig = (enabled: boolean, apiKey?: string, provider?: string) => cmd<void>("set_ai_polish_config", { enabled, ...(apiKey === undefined ? {} : { apiKey }), ...(provider === undefined ? {} : { provider }) });
export const getAiPolishApiKey = (provider?: string) => cmd<string>("get_ai_polish_api_key", opt("provider", provider));
export const saveAiPolishApiKey = (apiKey: string, provider?: string) => cmd<void>("set_ai_polish_api_key", { apiKey, ...(provider === undefined ? {} : { provider }) });
export const setJevProvider = (provider: JevProvider) => cmd<void>("set_jev_provider", { provider });
export const getJevConnection = (provider: JevProvider) => cmd<JevConnection>("get_jev_connection", { provider });
export const setJevConnection = (provider: JevProvider, baseUrl: string, model: string) => cmd<void>("set_jev_connection", { provider, baseUrl, model });
export const setJevFeatures = (features: JevFeatures) => cmd<void>("set_jev_features", { correctionReview: features.correction_review, polishAudit: features.polish_audit });
export const setScreenContextMode = (mode: ContextMode) => cmd<void>("set_screen_context_mode", { mode });
export const setPolishMode = (mode: ContextMode) => cmd<void>("set_polish_mode", { mode });
export const setWebSearchMode = (mode: ContextMode) => cmd<void>("set_web_search_mode", { mode });
export const setR2T2Config = (context: string, language: string | null) => cmd<void>("set_r2t2_config", { context, language });
export const getJevApiKey = (provider: JevProvider) => cmd<string>("get_jev_api_key", { provider });
export const setJevApiKey = (provider: JevProvider, apiKey: string) => cmd<void>("set_jev_api_key", { provider, apiKey });
export const listAiModels = (
  provider: string,
  baseUrl: string | undefined,
  apiKey: string,
  forceRefresh = false,
  openaiAuthMode?: OpenaiAuthMode,
  xaiAuthMode?: XaiAuthMode,
) => cmd<AiModelListPayload>("list_ai_models", {
  provider, baseUrl: baseUrl ?? null, apiKey, forceRefresh,
  openaiAuthMode: openaiAuthMode ?? null, xaiAuthMode: xaiAuthMode ?? null,
});
export const getUserProfile = noArg<UserProfile>("get_user_profile");
export const getProfileSaveStatus = noArg<ProfileSaveStatus>("get_profile_save_status");
export const retryProfileSave = noArg<void>("retry_profile_save");
export const setAutostartMinimized = (enabled: boolean) => cmd<void>("set_autostart_minimized", { enabled });
export const setHistorySettings = (enabled: boolean, saveAudio: boolean, retentionDays: number) => cmd<void>("set_history_settings", { enabled, saveAudio, retentionDays });
export const setAppProfileRules = (rules: AppProfileRule[]) => cmd<void>("set_app_profile_rules", { rules });
export const listTranscriptionHistory = (filter: PersistentHistoryFilter) => cmd<PersistentHistoryPage>("list_transcription_history", { filter });
export const getTranscriptionHistoryStats = noArg<PersistentHistoryStats>("get_transcription_history_stats");
export const deleteTranscriptionHistory = (id: number) => cmd<boolean>("delete_transcription_history", { id });
export const exportTranscriptionHistory = (format: "json" | "markdown") => cmd<string | null>("export_transcription_history", { format });
export const reprocessTranscriptionHistory = (id: number, kind: "polish" | "asr") => cmd<PersistentHistoryRecord>("reprocess_transcription_history", { id, kind });
export const addHotWord = (text: string, weight: number) => cmd<void>("add_hot_word", { text, weight });
export const removeHotWord = (text: string) => cmd<void>("remove_hot_word", { text });
export function setLlmProviderConfig(
  active: string, customBaseUrl?: string, customModel?: string, polishReasoningMode?: LlmReasoningMode,
  assistantReasoningMode?: LlmReasoningMode, assistantUseSeparateModel?: boolean, assistantModel?: string,
  assistantProvider?: string | null, openaiAuthMode?: OpenaiAuthMode | null, xaiAuthMode?: XaiAuthMode | null,
): Promise<void> {
  const args: InvokeArgs = {
    active, customBaseUrl: customBaseUrl ?? null, customModel: customModel ?? null,
    polishReasoningMode: polishReasoningMode ?? null, assistantReasoningMode: assistantReasoningMode ?? null,
    assistantUseSeparateModel: assistantUseSeparateModel ?? null, assistantModel: assistantModel ?? null,
    openaiAuthMode: openaiAuthMode ?? null, xaiAuthMode: xaiAuthMode ?? null,
  };
  if (assistantProvider !== undefined) { args.assistantProvider = assistantProvider; args.assistantProviderSet = true; }
  return cmd<void>("set_llm_provider_config", args);
}
export const setScreenVisionConfig = (enabled: boolean, provider: string, model: string) => cmd<void>("set_screen_vision_config", { enabled, provider, model });
export const getScreenVisionApiKey = (provider: string) => cmd<string>("get_screen_vision_api_key", { provider });
export const setScreenVisionApiKey = (provider: string, apiKey: string) => cmd<void>("set_screen_vision_api_key", { provider, apiKey });
export const setAssistantApiKey = (apiKey: string, provider?: string) => cmd<void>("set_assistant_api_key", { apiKey, provider });
export const getAssistantApiKey = (provider?: string) => cmd<string>("get_assistant_api_key", { provider });
export const getLlmReasoningSupport = (
  provider: string, baseUrl?: string, model?: string, apiFormat?: ApiFormat, reasoningMode?: LlmReasoningMode,
) => cmd<LlmReasoningSupport>("get_llm_reasoning_support", {
  provider, baseUrl: baseUrl ?? null, model: model ?? null, apiFormat: apiFormat ?? null, reasoningMode: reasoningMode ?? null,
});
export const exportUserProfile = noArg<string | null>("export_user_profile");
export const getHotkeyDiagnostic = noArg<HotkeyDiagnostic>("get_hotkey_diagnostic");
export const importUserProfile = (jsonData: string) => cmd<void>("import_user_profile", { jsonData });
export const submitUserCorrection = (original: string, corrected: string, rawOriginal?: string | null) => cmd<void>("submit_user_correction", { original, corrected, rawOriginal: rawOriginal ?? null });
export const setRecordingMode = (toggle: boolean) => cmd<void>("set_recording_mode", { toggle });
export const setTranslationTarget = (target: string | null) => cmd<boolean>("set_translation_target", { target });
export const setTranslationHotkey = (shortcut: string | null) => cmd<void>("set_translation_hotkey", { shortcut });
export const setCustomPrompt = (prompt: string | null) => cmd<void>("set_custom_prompt", { prompt });
export const setPolishStructureLevel = (level: PolishStructureLevel) => cmd<void>("set_polish_structure_level", { level });
export const setOpenaiFastMode = (enabled: boolean) => cmd<void>("set_openai_fast_mode", { enabled });
export const setAssistantHotkey = (shortcut: string | null) => cmd<void>("set_assistant_hotkey", { shortcut });
export const setAssistantSystemPrompt = (prompt: string | null) => cmd<void>("set_assistant_system_prompt", { prompt });
export const setSelectionAssistantConfig = (params: {
  enabled: boolean; autoScreenshot: boolean; screenshotRouting: boolean; customPrompt: string | null;
  translationTarget: string; excludedApps: string[]; useSeparateModel: boolean;
  provider?: string | null; model?: string | null; reasoningMode: LlmReasoningMode;
}) => cmd<void>("set_selection_assistant_config", params);
export const setSelectionApiKey = (provider: string, apiKey: string) => cmd<void>("set_selection_api_key", { provider, apiKey });
export const getSelectionApiKey = (provider: string) => cmd<string>("get_selection_api_key", { provider });
export const resizeSelectionWindow = (expanded: boolean) => cmd<void>("resize_selection_window", { expanded });
export const hideSelectionAssistant = () => cmd<void>("hide_selection_assistant", {});
export const startSelectionWindowDrag = () => cmd<void>("start_selection_window_drag", {});
export const getSelectionOverlayState = () => cmd<SelectionOverlayState | null>("get_selection_overlay_state", {});
export const copySelection = (text: string) => cmd<void>("copy_selection", { text });
export const replaceSelection = (params: { replacementText: string; sourceText: string; version: number }) => cmd<void>("replace_selection", params);
export const searchSelection = (text: string) => cmd<void>("search_selection", { text });
export const runSelectionAction = (action: "translate" | "explain" | "optimize", text: string, requestId: number) => cmd<string>("run_selection_action", { action, text, requestId });
export const cancelSelectionAction = () => cmd<boolean>("cancel_selection_action", {});
export const continueAssistantConversation = (params: {
  sessionId: number; initialRequest: string; initialResponse: string; history: AssistantConversationTurn[]; message: string;
}) => cmd<string>("continue_assistant_conversation", params);
export const cancelAssistantConversation = noArg<boolean>("cancel_assistant_conversation");
export const retryAssistantRequest = (params: { sessionId: number; request: string }) => cmd<string>("retry_assistant_request", params);
export const openAssistantSource = (url: string) => cmd<string>("open_assistant_source", { url });
export const setWebSearchConfig = (enabled: boolean, provider: WebSearchProvider, maxResults?: number) => cmd<void>("set_web_search_config", { enabled, provider, maxResults: maxResults ?? null });
export const setWebSearchApiKey = (provider: WebSearchProvider, apiKey: string) => cmd<void>("set_web_search_api_key", { provider, apiKey });
export const getWebSearchApiKey = (provider: WebSearchProvider) => cmd<string>("get_web_search_api_key", { provider });
export const addCustomProvider = (name: string, baseUrl: string, model: string, apiFormat: "openai_compat" | "anthropic") => cmd<string>("add_custom_provider", { name, baseUrl, model, apiFormat });
export const removeCustomProvider = (id: string) => cmd<void>("remove_custom_provider", { id });
export const removeCorrection = (original: string, corrected: string) => cmd<void>("remove_correction", { original, corrected });
export const validateCorrections = noArg<number>("validate_corrections");
export function setCorrectionValidationConfig(params: {
  enabled: boolean; useSeparateModel?: boolean; provider?: string | null; model?: string | null;
}): Promise<void> {
  const args: InvokeArgs = { enabled: params.enabled };
  if (params.useSeparateModel !== undefined) args.useSeparateModel = params.useSeparateModel;
  if (params.provider !== undefined) { args.provider = params.provider; args.providerSet = true; }
  if (params.model !== undefined) { args.model = params.model; args.modelSet = true; }
  return cmd<void>("set_correction_validation_config", args);
}
export const setOnlineAsrApiKey = (apiKey: string, keyringUser?: string) => cmd<void>("set_online_asr_api_key", { apiKey, keyringUser: keyringUser ?? null });
export const getOnlineAsrApiKey = noArg<string>("get_online_asr_api_key");
export const getOnlineAsrEndpoint = noArg<{ region: string; url: string }>("get_online_asr_endpoint");
export const setOnlineAsrEndpoint = (region: string) => cmd<{ region: string; url: string }>("set_online_asr_endpoint", { region });
export const getAlibabaAsrConfig = noArg<AlibabaAsrConfig>("get_alibaba_asr_config");
export const setAlibabaAsrModel = (model: string) => cmd<{ model: string }>("set_alibaba_asr_model", { model });
export const listAlibabaAsrModels = noArg<AlibabaModelsPayload>("list_alibaba_asr_models");
export const getModelsDir = noArg<{ path: string; is_custom: boolean }>("get_models_dir");
export const pickFolder = noArg<string | null>("pick_folder");
export const setModelsDir = (path: string | null, migrate: boolean) => cmd<ModelsDirUpdateResult>("set_models_dir", { path, migrate });

export { enableAutostart, disableAutostart, isAutostartEnabled };
