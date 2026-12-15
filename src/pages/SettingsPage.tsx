import { lazy, Suspense, useState, useEffect, useCallback, useRef, useMemo } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowLeft, Mic, Eye, Keyboard, ClipboardPaste, AudioLines, AudioWaveform, Zap, Sparkles, BookOpen,
  Plus, X, Minus, ChevronsUpDown, Globe, Cloud, Trash2, FolderOpen, RotateCcw, HardDrive, AlertTriangle, Ellipsis,
} from "lucide-react";
import { toast } from "sonner";
import { useDebouncedCallback } from "@/hooks/useDebouncedCallback";
import { useHotkeyCapture } from "@/hooks/useHotkeyCapture";
import { useExclusivePicker } from "@/hooks/useExclusivePicker";
import { useSystemSettings } from "@/hooks/useSystemSettings";
import { useModelDiscovery } from "@/hooks/useModelDiscovery";
import { useAsrEngineSettings } from "@/hooks/useAsrEngineSettings";
import { useModelDirectorySettings } from "@/hooks/useModelDirectorySettings";
import { useMicrophoneSettings } from "@/hooks/useMicrophoneSettings";
import {
  setInputMethodCommand, saveAiPolishApiKey, setScreenContextMode, setWebSearchMode, setPolishMode,
  getAiPolishApiKey, getGrokBuildOauthStatus, getOpenaiCodexOauthStatus, removeChatgptAccount, getUserProfile,
  addHotWord, listAiModels, removeHotWord, setLlmProviderConfig, setScreenVisionConfig, getScreenVisionApiKey,
  setScreenVisionApiKey, setLocalNumberFormatting, localNumberModel, setSoundEnabled, setTranslationTarget,
  setTranslationHotkey, setCustomPrompt, setPolishStructureLevel, setRecordingMode, addCustomProvider,
  removeCustomProvider, setAssistantHotkey, setAssistantSystemPrompt, setAssistantApiKey, getAssistantApiKey,
  loginGrokBuildOauth, loginOpenaiCodexOauth, startGrokBuildOauthDeviceCode, startOpenaiCodexOauthDeviceCode,
  completeGrokBuildOauthDeviceCode, completeOpenaiCodexOauthDeviceCode, logoutGrokBuildOauth,
  logoutOpenaiCodexOauth, setOpenaiFastMode, setWebSearchConfig, setWebSearchApiKey, getWebSearchApiKey,
  hideMainWindow, type ModelConnectionRequest,
} from "@/api/tauri";
import ModelConnectionTest from "@/components/settings/ModelConnectionTest";
import type {
  ContextMode, CustomProvider, UserProfile, ApiFormat, GrokBuildOauthDeviceCodeChallenge, GrokBuildOauthStatus,
  LlmReasoningMode, LlmReasoningSupport, OpenaiAuthMode, OpenaiCodexOauthDeviceCodeChallenge,
  OpenaiCodexOauthStatus, PolishStructureLevel, WebSearchProvider, XaiAuthMode,
} from "@/types";
import { useRecordingContext } from "@/contexts/RecordingContext";
import SecretInput from "@/components/SecretInput";
import Kbd from "@/components/Kbd";
import TitleBar from "@/components/TitleBar";
import AppearanceSettingsSection from "@/components/settings/AppearanceSettingsSection";
import TranslationSettingsSection from "@/components/settings/TranslationSettingsSection";
import SystemSettingsSections from "@/components/settings/SystemSettingsSections";
import SelectionAssistantSettingsSection from "@/components/settings/SelectionAssistantSettingsSection";
import AppProfileRulesSettingsSection from "@/components/settings/AppProfileRulesSettingsSection";
import HistorySettingsSection from "@/components/settings/HistorySettingsSection";
import PolishStructureControl from "@/components/settings/PolishStructureControl";
import ProcessingModeControl from "@/components/settings/ProcessingModeControl";
import JevSettingsSection from "@/components/settings/JevSettingsSection";
import GpuIdleUnloadControl from "@/components/settings/GpuIdleUnloadControl";
import AudioProcessingControl from "@/components/settings/AudioProcessingControl";
import { SettingsDisclosure, SettingsReveal } from "@/components/settings/SettingsReveal";
import ScreenVisionModelPicker from "@/components/settings/ScreenVisionModelPicker";
import R2T2SettingsSection from "@/components/settings/R2T2SettingsSection";
import {
  AuthModeToggle, bindPicker, filterModels, filterProviders, ModelComboPicker,
  OAuthActionBlock, OptionPicker, ToggleSwitch, useReasoningSupport,
} from "@/components/settings/SettingsControls";
import { prefersReducedMotion } from "@/lib/motion";
import { PADDING, INPUT_METHOD_KEY, DEFAULT_HOTKEY, AI_POLISH_ENABLED_KEY, SOUND_ENABLED_KEY, RECORDING_MODE_KEY } from "@/lib/constants";
import { formatAsrEngineDescription, getAsrEngineCapability } from "@/lib/asrEngineCapabilities";
import {
  resolveAssistantModelForProviderChange, resolveAssistantModelForPolishProviderChange, resolveAssistantModelState,
  resolveAssistantModelToggleState, resolveAssistantProviderToPersist, resolveEffectiveAssistantProvider,
  shouldShowFastModeToggle,
} from "@/lib/fastMode";
import { effectiveXaiAuthMode, shouldShowGrokBuildAuth } from "@/lib/grokBuildAuth";
import { hasLlmAuth } from "@/lib/llmAuth";
import { formatHotkeyForDisplay } from "@/lib/hotkey";
import { resolveAssistantLlmReasoningProbeTarget, resolveLlmReasoningProbeTarget } from "@/lib/llmReasoningProbe";
import {
  findLlmPreset, resolveModelId, findReasoningModeOption, isFixedPresetProvider,
  llmProviderOptions, reasoningModeOptions, resolveLlmBaseUrl, resolveLlmModel,
} from "@/lib/llmModelOptions";
import { readLocalStorage, writeLocalStorage } from "@/lib/storage";
import { useTranslation } from "react-i18next";

const CorrectionRulesModal = lazy(() => import("@/components/settings/CorrectionRulesModal"));
const DEFAULT_SCREEN_VISION_PROVIDER = "openai";
const DEFAULT_SCREEN_VISION_MODEL = findLlmPreset("openai").defaultModel;
const LLM_PROVIDER_DRAFTS_KEY = "light-whisper-llm-provider-drafts";

const engineOptions = [
  { key: "qwen3-asr-0.6b", icon: Zap, label: "Qwen3-ASR 0.6B Q8", labelKey: undefined, descKey: "settings.qwen3Asr06Desc" },
  { key: "confucius4-r2t2", icon: AudioWaveform, label: "Confucius4-R2T2 Q8", labelKey: undefined, descKey: "settings.r2t2Desc" },
  { key: "glm-asr", icon: Globe, label: "GLM-ASR", labelKey: undefined, descKey: "settings.glmAsrDesc" },
  { key: "alibaba-asr", icon: Cloud, label: "Alibaba DashScope", labelKey: "settings.alibabaAsrLabel", descKey: "settings.alibabaAsrDesc" },
] as const;

const isOnlineEngineKey = (engine: string) => getAsrEngineCapability(engine)?.execution === "cloud";
const engineOptionLabel = (option: (typeof engineOptions)[number], translate: (k: string) => string) =>
  option.labelKey ? translate(option.labelKey) : option.label;
const asrCapabilityTagKeys = (engineKey: string) => {
  const cap = getAsrEngineCapability(engineKey);
  return cap ? [
    cap.execution === "local" ? "settings.capabilityLocal" : "settings.capabilityCloud",
    cap.interim ? "settings.capabilityFinalInterim" : "settings.capabilityFinalOnly",
  ] : [];
};

const inputOptions = [
  { key: "sendInput" as const, icon: Keyboard, labelKey: "settings.directInput", descKey: "settings.directInputDesc" },
  { key: "clipboard" as const, icon: ClipboardPaste, labelKey: "settings.clipboardPaste", descKey: "settings.clipboardPasteDesc" },
];
const recordingModeOptions: Array<{ key: "hold" | "toggle"; labelKey: string; descKey: string }> = [
  { key: "hold", labelKey: "settings.holdToTalk", descKey: "settings.holdToTalkDesc" },
  { key: "toggle", labelKey: "settings.toggleMode", descKey: "settings.toggleModeDesc" },
];
const webSearchProviderOptions: Array<{ key: WebSearchProvider; labelKey: string; descKey: string }> = [
  { key: "model_native", labelKey: "settings.webSearchModelNative", descKey: "settings.webSearchModelNativeDesc" },
  { key: "bing", labelKey: "settings.webSearchBing", descKey: "settings.webSearchBingDesc" },
  { key: "exa", labelKey: "settings.webSearchExa", descKey: "settings.webSearchExaDesc" },
  { key: "tavily", labelKey: "settings.webSearchTavily", descKey: "settings.webSearchTavilyDesc" },
  { key: "google", labelKey: "settings.webSearchGoogle", descKey: "settings.webSearchGoogleDesc" },
  { key: "keenable", labelKey: "settings.webSearchKeenable", descKey: "settings.webSearchKeenableDesc" },
];
const webSearchKeyLabels: Record<"tavily" | "google" | "exa" | "keenable", [string, string]> = {
  google: ["settings.webSearchGoogleApiKeyLabel", "settings.webSearchGoogleKeyPlaceholder"],
  exa: ["settings.webSearchExaApiKeyLabel", "settings.webSearchExaKeyPlaceholder"],
  keenable: ["settings.webSearchKeenableApiKeyLabel", "settings.webSearchKeenableKeyPlaceholder"],
  tavily: ["settings.webSearchTavilyApiKeyLabel", "settings.webSearchTavilyKeyPlaceholder"],
};
const navSections = [
  { id: "appearance", labelKey: "settings.appearance" }, { id: "engine", labelKey: "settings.engine" },
  { id: "hotkey", labelKey: "settings.hotkeySection" }, { id: "microphone", labelKey: "settings.microphone" },
  { id: "input", labelKey: "settings.inputMethod" }, { id: "ai-polish", labelKey: "settings.aiPolish" },
  { id: "context", labelKey: "settings.contextAndSearch" }, { id: "jev", labelKey: "settings.jevNav" },
  { id: "assistant", labelKey: "settings.assistant" }, { id: "selection-assistant", labelKey: "settings.selectionAssistant" },
  { id: "translation", labelKey: "settings.translation" }, { id: "app-profiles", labelKey: "settings.appProfiles" },
  { id: "history-settings", labelKey: "settings.historySettings" }, { id: "vocabulary", labelKey: "settings.vocabulary" },
  { id: "startup", labelKey: "settings.startup" },
] as const;

const webSearchProviderNeedsKey = (p: WebSearchProvider): p is "tavily" | "google" | "exa" | "keenable" => p in webSearchKeyLabels;
const sourceLabels: Record<string, string> = { user: "settings.sourceManual", learned: "settings.sourceLearned" };
const sourceColors: Record<string, string> = { user: "var(--color-accent)", learned: "var(--color-learned)" };

interface LlmProviderDraft { baseUrl: string; model: string; }
type LlmProviderDraftMap = Record<string, LlmProviderDraft>;
interface LlmProviderSaveConfig {
  provider: string; baseUrl: string; model: string; polishReasoningMode: LlmReasoningMode;
  assistantReasoningMode: LlmReasoningMode; assistantUseSeparateModel: boolean; assistantModel: string;
  assistantProvider?: string | null; openaiAuthMode: OpenaiAuthMode | null; xaiAuthMode: XaiAuthMode | null;
}

function resolveEffectiveProvider(key: string, customProviders: CustomProvider[]): string {
  if (llmProviderOptions.some((o) => o.key === key) || customProviders.some((p) => p.id === key)) return key;
  return customProviders.length > 0 ? customProviders[customProviders.length - 1].id : "cerebras";
}

function readLlmProviderDrafts(): LlmProviderDraftMap {
  const raw = readLocalStorage(LLM_PROVIDER_DRAFTS_KEY);
  if (!raw) return {};
  try {
    const parsed = JSON.parse(raw) as LlmProviderDraftMap;
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch { return {}; }
}

export default function SettingsPage({
  onNavigate, active, animClass = "",
}: {
  onNavigate: (v: "main" | "settings" | "history") => void; active: boolean; animClass?: string;
}) {
  const { t } = useTranslation();
  const { isRecording, retryModel, hotkeyDisplay, setHotkey, hotkeyError, hotkeyDiagnostic } = useRecordingContext();
  const [profile, setProfile] = useState<UserProfile | null>(null);
  const [profileLoadError, setProfileLoadError] = useState(false);
  const [profileLoadPending, setProfileLoadPending] = useState(false);
  const [numberFormatSaving, setNumberFormatSaving] = useState(false);
  const [numberModel, setNumberModel] = useState<boolean | "downloading" | null>(null);
  const numberFormatting = profile?.local_number_formatting ?? false;
  const settingsReady = profile !== null && !profileLoadError;

  useEffect(() => {
    if (numberFormatting) void localNumberModel(false).then((ready) => setNumberModel((prev) => prev || ready), () => {});
  }, [numberFormatting]);

  const [activeNavSection, setActiveNavSection] = useState("appearance");
  const [navIndicatorStyle, setNavIndicatorStyle] = useState<{ left: number; width: number } | null>(null);
  const settingsContentRef = useRef<HTMLDivElement | null>(null);
  const navScrollRef = useRef<HTMLDivElement | null>(null);
  const isNavClickScrolling = useRef(false);
  const navScrollTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    const container = settingsContentRef.current;
    if (!container) return;
    const sectionEls = navSections.map(({ id }) => container.querySelector(`[data-nav-id="${id}"]`)).filter(Boolean) as Element[];
    if (!sectionEls.length) return;
    let frame = 0;
    const updateSection = () => {
      frame = 0;
      if (isNavClickScrolling.current) return;
      const atBottom = container.scrollHeight > container.clientHeight && container.scrollTop + container.clientHeight >= container.scrollHeight - 2;
      const top = container.getBoundingClientRect().top + container.clientHeight * 0.1;
      const current = atBottom ? sectionEls[sectionEls.length - 1]
        : sectionEls.reduce((sel, sec) => (sec.getBoundingClientRect().top <= top ? sec : sel), sectionEls[0]);
      const id = (current as HTMLElement).dataset.navId;
      if (id) setActiveNavSection(id);
    };
    const finishScroll = () => { clearTimeout(navScrollTimer.current); isNavClickScrolling.current = false; };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(updateSection);
      clearTimeout(navScrollTimer.current);
      navScrollTimer.current = setTimeout(finishScroll, 180);
    };
    updateSection();
    container.addEventListener("scroll", onScroll, { passive: true });
    container.addEventListener("scrollend", finishScroll);
    container.addEventListener("wheel", finishScroll, { passive: true });
    container.addEventListener("touchstart", finishScroll, { passive: true });
    container.addEventListener("keydown", finishScroll);
    return () => {
      cancelAnimationFrame(frame); finishScroll();
      container.removeEventListener("scroll", onScroll);
      container.removeEventListener("scrollend", finishScroll);
      container.removeEventListener("wheel", finishScroll);
      container.removeEventListener("touchstart", finishScroll);
      container.removeEventListener("keydown", finishScroll);
    };
  }, [settingsReady]);

  const handleNavClick = useCallback((id: string) => {
    const container = settingsContentRef.current;
    const target = container?.querySelector(`[data-nav-id="${id}"]`) as HTMLElement | null;
    if (!container || !target) return;
    setActiveNavSection(id);
    isNavClickScrolling.current = true;
    const scrollMarginTop = Number.parseFloat(window.getComputedStyle(target).scrollMarginTop) || 0;
    const top = Math.min(
      Math.max(0, container.scrollHeight - container.clientHeight),
      Math.max(0, container.scrollTop + target.getBoundingClientRect().top - container.getBoundingClientRect().top - scrollMarginTop),
    );
    if (Math.abs(container.scrollTop - top) < 1 || prefersReducedMotion()) {
      container.scrollTo({ top, behavior: "instant" });
      isNavClickScrolling.current = false;
      return;
    }
    container.scrollTo({ top, behavior: "smooth" });
  }, []);

  useEffect(() => {
    const navEl = navScrollRef.current;
    if (!navEl || !active) return;
    const updateIndicator = () => {
      const activeBtn = navEl.querySelector(`[data-nav-tab="${activeNavSection}"]`) as HTMLElement | null;
      if (!activeBtn) return;
      navEl.scrollTo({
        left: activeBtn.offsetLeft - navEl.offsetWidth / 2 + activeBtn.offsetWidth / 2,
        behavior: prefersReducedMotion() ? "instant" : "smooth",
      });
      setNavIndicatorStyle({ left: activeBtn.offsetLeft, width: activeBtn.offsetWidth });
    };
    updateIndicator();
    window.addEventListener("resize", updateIndicator);
    return () => window.removeEventListener("resize", updateIndicator);
  }, [activeNavSection, active, t, settingsReady]);

  type PickerId = "provider" | "model" | "assistantModel" | "assistantProvider" | "assistantReasoning" | "polishReasoning" | "recordingMode" | "microphone" | "webSearchProvider" | "language" | "alibabaModel" | "engine" | "chatgptAccount" | "assistantChatgptAccount" | "selectionChatgptAccount";
  const picker = useExclusivePicker<PickerId>();
  const providerSearchInputRef = useRef<HTMLInputElement | null>(null);
  const modelSearchInputRef = useRef<HTMLInputElement | null>(null);
  const assistantModelSearchInputRef = useRef<HTMLInputElement | null>(null);

  const [translationHotkeyDisplay, setTranslationHotkeyDisplay] = useState("");
  const [assistantHotkeyDisplay, setAssistantHotkeyDisplay] = useState("");
  const mainHotkeyCapture = useHotkeyCapture({ save: async (s) => { await setHotkey(s); }, label: t("settings.hotkeyLabel") });
  const translationHotkeyCapture = useHotkeyCapture({
    save: async (s) => { await setTranslationHotkey(s); setTranslationHotkeyDisplay(formatHotkeyForDisplay(s)); },
    label: t("settings.translationHotkeyLabel"),
  });
  const assistantHotkeyCapture = useHotkeyCapture({
    save: async (s) => { await setAssistantHotkey(s); setAssistantHotkeyDisplay(formatHotkeyForDisplay(s)); },
    label: t("settings.assistantHotkeyLabel"),
  });

  const [recordingMode, setRecordingModeState] = useState<"hold" | "toggle">(() => readLocalStorage(RECORDING_MODE_KEY) === "toggle" ? "toggle" : "hold");
  const [inputMethod, setInputMethod] = useState<"sendInput" | "clipboard">(() => readLocalStorage(INPUT_METHOD_KEY) === "clipboard" ? "clipboard" : "sendInput");
  const [soundEnabled, setSoundEnabledState] = useState(() => readLocalStorage(SOUND_ENABLED_KEY) !== "false");
  const [aiPolishEnabled, setAiPolishEnabled] = useState(() => readLocalStorage(AI_POLISH_ENABLED_KEY) === "true");
  const [aiPolishApiKey, setAiPolishApiKey] = useState("");
  const [openaiCodexOauthStatus, setOpenaiCodexOauthStatus] = useState<OpenaiCodexOauthStatus>({ loggedIn: false });
  const [openaiCodexOauthLoading, setOpenaiCodexOauthLoading] = useState(false);
  const [chatgptSelectedClientId, setChatgptSelectedClientId] = useState<string | null>(null);
  const savedChatgptAccounts = openaiCodexOauthStatus.savedAccounts ?? [];
  const chatgptLoginClientId = chatgptSelectedClientId ?? openaiCodexOauthStatus.clientId ?? savedChatgptAccounts[savedChatgptAccounts.length - 1]?.clientId;
  const [chatgptAccountAction, setChatgptAccountAction] = useState<{ pickerId: string; clientId: string } | null>(null);
  const [openaiCodexOauthDeviceCode, setOpenaiCodexOauthDeviceCode] = useState<OpenaiCodexOauthDeviceCodeChallenge | null>(null);
  const [grokBuildOauthStatus, setGrokBuildOauthStatus] = useState<GrokBuildOauthStatus>({ loggedIn: false });
  const [grokBuildOauthLoading, setGrokBuildOauthLoading] = useState(false);
  const [grokBuildOauthDeviceCode, setGrokBuildOauthDeviceCode] = useState<GrokBuildOauthDeviceCodeChallenge | null>(null);

  const [aiModelSearch, setAiModelSearch] = useState("");
  const [assistantModelSearch, setAssistantModelSearch] = useState("");
  const [providerSearch, setProviderSearch] = useState("");
  const [assistantProviderSearch, setAssistantProviderSearch] = useState("");
  const [providerDrafts, setProviderDrafts] = useState<LlmProviderDraftMap>(readLlmProviderDrafts);
  const [llmProvider, setLlmProvider] = useState("cerebras");
  const polishProviderRef = useRef(llmProvider);
  polishProviderRef.current = llmProvider;
  const polishKeyRequestIdRef = useRef(0);
  const polishKeyEditIdRef = useRef(0);
  const polishKeyDraftsRef = useRef<Record<string, { value: string; id: number }>>({});
  const [customBaseUrl, setCustomBaseUrl] = useState("");
  const [customModel, setCustomModel] = useState("");
  const [assistantUseSeparateModel, setAssistantUseSeparateModel] = useState(false);
  const [assistantModel, setAssistantModel] = useState("");
  const [assistantProvider, setAssistantProviderState] = useState("");
  const [assistantApiKeyState, setAssistantApiKeyState] = useState("");
  const assistantKeyRequestIdRef = useRef(0);
  const assistantKeyEditIdRef = useRef(0);
  const assistantKeyDraftsRef = useRef<Record<string, { value: string; id: number }>>({});
  const [assistantKeySaves, setAssistantKeySaves] = useState<Record<string, { id: number; status: "saving" | "saved" | "error" }>>({});

  const [openaiAuthMode, setOpenaiAuthModeState] = useState<OpenaiAuthMode | null>(null);
  const [xaiAuthMode, setXaiAuthModeState] = useState<XaiAuthMode | null>(null);
  const [openaiFastMode, setOpenaiFastModeState] = useState(false);
  const [polishReasoningMode, setPolishReasoningMode] = useState<LlmReasoningMode>("provider_default");
  const [assistantReasoningMode, setAssistantReasoningMode] = useState<LlmReasoningMode>("provider_default");
  const [customProviders, setCustomProviders] = useState<CustomProvider[]>([]);
  const [addingProvider, setAddingProvider] = useState(false);
  const [newProviderName, setNewProviderName] = useState("");
  const [newProviderBaseUrl, setNewProviderBaseUrl] = useState("");
  const [newProviderModel, setNewProviderModel] = useState("");
  const [newProviderFormat, setNewProviderFormat] = useState<ApiFormat>("openai_compat");

  const availableLlmProviders = useMemo(
    () => [...llmProviderOptions.map((o) => o.key), ...customProviders.map((p) => p.id)],
    [customProviders],
  );
  const providerSupportsCustomEndpoint = customProviders.some((p) => p.id === llmProvider);
  const effectiveAssistantProvider = resolveEffectiveAssistantProvider({
    assistantUseSeparateModel, assistantProvider, llmProvider, availableProviders: availableLlmProviders,
  });
  const assistantProviderRef = useRef(effectiveAssistantProvider);
  assistantProviderRef.current = effectiveAssistantProvider;
  const assistantProviderToPersist = resolveAssistantProviderToPersist({
    assistantUseSeparateModel, assistantProvider, availableProviders: availableLlmProviders,
  });
  const polishManualApiKey = aiPolishApiKey.trim();
  const assistantManualApiKey = assistantApiKeyState.trim() || (effectiveAssistantProvider === llmProvider ? polishManualApiKey : "");
  const effectiveOpenaiAuthMode: OpenaiAuthMode = openaiAuthMode ?? (openaiCodexOauthStatus.loggedIn ? "oauth" : "api_key");
  const openaiPlanReady = openaiCodexOauthStatus.loggedIn && openaiCodexOauthStatus.planUsageEnabled !== false;
  const effectiveXaiAuthModeValue: XaiAuthMode = effectiveXaiAuthMode({ storedMode: xaiAuthMode, loggedIn: grokBuildOauthStatus.loggedIn });
  const assistantUsesOpenaiOauth = effectiveAssistantProvider === "openai" && effectiveOpenaiAuthMode === "oauth" && openaiPlanReady;
  const polishHasAuth = hasLlmAuth({
    provider: llmProvider, apiKey: polishManualApiKey, openaiAuthMode: effectiveOpenaiAuthMode,
    openaiOauthReady: openaiPlanReady, xaiAuthMode: effectiveXaiAuthModeValue, grokOauthReady: grokBuildOauthStatus.loggedIn,
  });
  const assistantHasAuth = hasLlmAuth({
    provider: effectiveAssistantProvider, apiKey: assistantManualApiKey, openaiAuthMode: effectiveOpenaiAuthMode,
    openaiOauthReady: openaiPlanReady, xaiAuthMode: effectiveXaiAuthModeValue, grokOauthReady: grokBuildOauthStatus.loggedIn,
  });
  const oauthModelIdentity = [
    openaiCodexOauthStatus.loggedIn ? "connected" : "disconnected", openaiCodexOauthStatus.accountId ?? "",
    openaiCodexOauthStatus.clientId ?? "", openaiCodexOauthStatus.planUsageEnabled === false ? "plan-denied" : "plan-ready",
    openaiCodexOauthStatus.email ?? "",
  ].join(":");
  const grokOauthModelIdentity = [
    grokBuildOauthStatus.loggedIn ? "connected" : "disconnected", grokBuildOauthStatus.accountId ?? "", grokBuildOauthStatus.email ?? "",
  ].join(":");
  const modelTestAuthIdentity = JSON.stringify([oauthModelIdentity, grokOauthModelIdentity]);
  const authContextToken = (prov: string, key: string) =>
    prov === "openai" && effectiveOpenaiAuthMode === "oauth" ? `oauth:${oauthModelIdentity}`
      : prov === "xai" && effectiveXaiAuthModeValue === "oauth" ? `grok-oauth:${grokOauthModelIdentity}` : `key:${key}`;
  const polishModelsContext = JSON.stringify([llmProvider, customBaseUrl.trim(), authContextToken(llmProvider, polishManualApiKey)]);
  const assistantCustomProvider = customProviders.find((p) => p.id === effectiveAssistantProvider);
  const assistantModelsContext = JSON.stringify([
    effectiveAssistantProvider,
    assistantCustomProvider?.base_url ?? findLlmPreset(effectiveAssistantProvider).baseUrl,
    authContextToken(effectiveAssistantProvider, assistantManualApiKey),
  ]);

  const [newHotWord, setNewHotWord] = useState("");
  const [translationTarget, setTranslationTargetState] = useState<string | null>(null);
  const [customPromptState, setCustomPromptState] = useState("");
  const [polishStructureLevel, setPolishStructureLevelState] = useState<PolishStructureLevel>("off");
  const polishStructureSaveIdRef = useRef(0);
  const [assistantPromptState, setAssistantPromptState] = useState("");
  const [modeSaving, setModeSaving] = useState(false);
  const modeSavingRef = useRef(false);
  const [screenContextEnabled, setScreenContextEnabledState] = useState(false);
  const [screenVisionEnabled, setScreenVisionEnabled] = useState(false);
  const [screenVisionProvider, setScreenVisionProvider] = useState(DEFAULT_SCREEN_VISION_PROVIDER);
  const [screenVisionModel, setScreenVisionModel] = useState(DEFAULT_SCREEN_VISION_MODEL);
  const [screenVisionApiKey, setScreenVisionApiKeyState] = useState("");
  const screenVisionKeyRequestIdRef = useRef(0);
  const screenVisionKeyEditIdRef = useRef(0);
  const screenVisionKeyDraftsRef = useRef<Record<string, { value: string; id: number }>>({});
  const screenVisionBaseUrl = customProviders.find((p) => p.id === screenVisionProvider)?.base_url ?? findLlmPreset(screenVisionProvider).baseUrl;
  const [webSearchEnabled, setWebSearchEnabledState] = useState(false);
  const [webSearchProvider, setWebSearchProviderState] = useState<WebSearchProvider>("model_native");
  const [webSearchMaxResults, setWebSearchMaxResultsState] = useState(5);
  const [webSearchApiKey, setWebSearchApiKeyState] = useState("");
  const webSearchKeyRequestIdRef = useRef(0);
  const [validationEnabled, setValidationEnabled] = useState(false);
  const [validationUseSeparateModel, setValidationUseSeparateModel] = useState(false);
  const [validationProvider, setValidationProvider] = useState<string | null>(null);
  const [validationModel, setValidationModel] = useState("");
  const [validationRunning, setValidationRunning] = useState(false);
  const [validationResult, setValidationResult] = useState<string | null>(null);
  const [correctionModalOpen, setCorrectionModalOpen] = useState(false);
  const correctionManageButtonRef = useRef<HTMLButtonElement>(null);

  const aiPolishKeySave = useDebouncedCallback(async (value: string, provider: string, id: number) => {
    try {
      await saveAiPolishApiKey(value, provider);
      if (polishKeyDraftsRef.current[provider]?.id === id) delete polishKeyDraftsRef.current[provider];
    } catch { void 0; }
  }, 600, { onUnmount: "flush" });
  const assistantKeySave = useDebouncedCallback(async (value: string, provider: string, id: number) => {
    const updateStatus = (status: "saving" | "saved" | "error") => setAssistantKeySaves((prev) =>
      prev[provider]?.id === id ? { ...prev, [provider]: { id, status } } : prev);
    updateStatus("saving");
    try {
      await setAssistantApiKey(value, provider);
      if (assistantKeyDraftsRef.current[provider]?.id === id) delete assistantKeyDraftsRef.current[provider];
      updateStatus("saved");
    } catch { updateStatus("error"); }
  }, 600, { onUnmount: "flush" });
  const screenVisionKeySave = useDebouncedCallback(async (provider: string, value: string, id: number) => {
    try {
      await setScreenVisionApiKey(provider, value);
      if (screenVisionKeyDraftsRef.current[provider]?.id === id) delete screenVisionKeyDraftsRef.current[provider];
    } catch { toast.error(t("toast.screenVisionKeySaveFailed")); }
  }, 600, { onUnmount: "flush" });
  const webSearchKeySave = useDebouncedCallback((provider: WebSearchProvider, value: string) =>
    setWebSearchApiKey(provider, value).catch(() => { toast.error(t("settings.webSearchKeySaveFailed")); }), 600, { onUnmount: "flush" });
  const webSearchConfigSave = useDebouncedCallback((enabled: boolean, provider: WebSearchProvider, maxResults: number) =>
    setWebSearchConfig(enabled, provider, maxResults).catch(() => {}), 400, { onUnmount: "flush" });
  const llmConfigSave = useDebouncedCallback(({
    provider, baseUrl, model, polishReasoningMode, assistantReasoningMode, assistantUseSeparateModel,
    assistantModel, assistantProvider, openaiAuthMode, xaiAuthMode,
  }: LlmProviderSaveConfig) => setLlmProviderConfig(
    provider, baseUrl || undefined, model || undefined, polishReasoningMode, assistantReasoningMode,
    assistantUseSeparateModel, assistantModel || undefined, assistantProvider, openaiAuthMode, xaiAuthMode,
  ).catch(() => {}), 400, { onUnmount: "flush" });
  const scheduleLlmConfigSave = useCallback((patch: Partial<LlmProviderSaveConfig>) => {
    llmConfigSave.schedule({
      provider: llmProvider, baseUrl: customBaseUrl, model: customModel, polishReasoningMode, assistantReasoningMode,
      assistantUseSeparateModel, assistantModel, assistantProvider: assistantProviderToPersist, openaiAuthMode, xaiAuthMode, ...patch,
    });
  }, [assistantModel, assistantProviderToPersist, assistantReasoningMode, assistantUseSeparateModel, customBaseUrl, customModel, llmConfigSave, llmProvider, openaiAuthMode, polishReasoningMode, xaiAuthMode]);
  const customPromptSave = useDebouncedCallback((v: string) => { setCustomPrompt(v.trim() || null).catch(() => { toast.error(t("toast.customPromptSaveFailed")); }); }, 800, { onUnmount: "flush" });
  const assistantPromptSave = useDebouncedCallback((v: string) => { setAssistantSystemPrompt(v.trim() || null).catch(() => { toast.error(t("toast.assistantPromptSaveFailed")); }); }, 800, { onUnmount: "flush" });

  const updateProviderDraft = useCallback((provider: string, baseUrl: string, model: string) => {
    setProviderDrafts((prev) => {
      const next = { ...prev, [provider]: { baseUrl, model } };
      writeLocalStorage(LLM_PROVIDER_DRAFTS_KEY, JSON.stringify(next));
      return next;
    });
  }, []);
  const resolveProviderDraft = useCallback((provider: string) => {
    const draft = providerDrafts[provider];
    const cp = customProviders.find((p) => p.id === provider);
    if (cp) return { baseUrl: draft?.baseUrl ?? cp.base_url, model: draft?.model ?? cp.model };
    const preset = findLlmPreset(provider);
    return { baseUrl: isFixedPresetProvider(provider) ? preset.baseUrl : (draft?.baseUrl ?? preset.baseUrl), model: resolveLlmModel(provider, draft?.model) };
  }, [providerDrafts, customProviders]);

  const loadSlotKey = async (
    provider: string,
    reqRef: React.MutableRefObject<number>,
    draftsRef: React.MutableRefObject<Record<string, { value: string; id: number }>>,
    setVal: (v: string) => void,
    fetchKey: (p: string) => Promise<string>,
    activeRef?: React.MutableRefObject<string>,
  ) => {
    const reqId = ++reqRef.current;
    const draft = draftsRef.current[provider];
    setVal(draft?.value ?? "");
    const current = () => reqId === reqRef.current && (!activeRef || provider === activeRef.current) && !draft && !draftsRef.current[provider];
    try {
      const key = (await fetchKey(provider)) || "";
      if (current()) setVal(key);
      return key;
    } catch {
      if (current()) setVal("");
      return "";
    }
  };
  const refreshAiPolishKey = useCallback((provider = polishProviderRef.current) =>
    provider !== polishProviderRef.current ? Promise.resolve("")
      : loadSlotKey(provider, polishKeyRequestIdRef, polishKeyDraftsRef, setAiPolishApiKey, (p) => getAiPolishApiKey(p), polishProviderRef), []);
  const refreshAssistantKey = useCallback((provider = assistantProviderRef.current) =>
    loadSlotKey(provider, assistantKeyRequestIdRef, assistantKeyDraftsRef, setAssistantApiKeyState, (p) => getAssistantApiKey(p), assistantProviderRef), []);
  const refreshScreenVisionKey = useCallback((provider: string) =>
    loadSlotKey(provider, screenVisionKeyRequestIdRef, screenVisionKeyDraftsRef, setScreenVisionApiKeyState, (p) => getScreenVisionApiKey(p)), []);
  const refreshWebSearchKey = useCallback(async (provider: WebSearchProvider) => {
    const requestId = ++webSearchKeyRequestIdRef.current;
    if (!webSearchProviderNeedsKey(provider)) { setWebSearchApiKeyState(""); return ""; }
    try {
      await webSearchKeySave.flush();
      const key = (await getWebSearchApiKey(provider)) || "";
      if (requestId === webSearchKeyRequestIdRef.current) setWebSearchApiKeyState(key);
      return key;
    } catch {
      if (requestId === webSearchKeyRequestIdRef.current) setWebSearchApiKeyState("");
      return "";
    }
  }, [webSearchKeySave]);
  const refreshOpenaiCodexOauthStatus = useCallback(async () => {
    try { const s = await getOpenaiCodexOauthStatus(); setOpenaiCodexOauthStatus(s); return s; }
    catch { const f = { loggedIn: false } as OpenaiCodexOauthStatus; setOpenaiCodexOauthStatus(f); return f; }
  }, []);
  const refreshGrokBuildOauthStatus = useCallback(async () => {
    try { const s = await getGrokBuildOauthStatus(); setGrokBuildOauthStatus(s); return s; }
    catch { const f = { loggedIn: false } as GrokBuildOauthStatus; setGrokBuildOauthStatus(f); return f; }
  }, []);

  const refreshProfile = useCallback(async () => {
    setProfileLoadPending(true);
    try {
      const p = await getUserProfile();
      setProfile(p); setProfileLoadError(false);
      const cps = p.llm_provider.custom_providers ?? [];
      setCustomProviders(cps);
      const nextProvider = resolveEffectiveProvider(p.llm_provider.active || "cerebras", cps);
      const cp = cps.find((c) => c.id === nextProvider);
      const preset = findLlmPreset(nextProvider);
      const nextBaseUrl = cp ? cp.base_url : resolveLlmBaseUrl(nextProvider, p.llm_provider.custom_base_url ?? preset.baseUrl);
      const nextModel = cp ? cp.model : resolveLlmModel(nextProvider, p.llm_provider.custom_model ?? preset.defaultModel);
      const nextAssistantUseSeparateModel = Boolean(p.llm_provider.assistant_use_separate_model);
      const nextAssistantProvider = resolveEffectiveAssistantProvider({
        assistantUseSeparateModel: nextAssistantUseSeparateModel, assistantProvider: p.llm_provider.assistant_provider,
        llmProvider: nextProvider, availableProviders: [...llmProviderOptions.map((o) => o.key), ...cps.map((c) => c.id)],
      });
      const assistantCp = cps.find((c) => c.id === nextAssistantProvider);
      const nextAssistantDefaultModel = assistantCp ? assistantCp.model : resolveLlmModel(nextAssistantProvider, findLlmPreset(nextAssistantProvider).defaultModel);
      polishProviderRef.current = nextProvider;
      setLlmProvider(nextProvider);
      void refreshAiPolishKey(nextProvider);
      setCustomBaseUrl(nextBaseUrl); setCustomModel(nextModel);
      setAssistantUseSeparateModel(nextAssistantUseSeparateModel);
      setAssistantModel(resolveAssistantModelState({
        assistantUseSeparateModel: nextAssistantUseSeparateModel, savedAssistantModel: p.llm_provider.assistant_model,
        polishModel: nextModel, assistantDefaultModel: nextAssistantDefaultModel,
      }));
      setAssistantProviderState(nextAssistantUseSeparateModel ? p.llm_provider.assistant_provider ?? "" : "");
      setPolishReasoningMode(p.llm_provider.polish_reasoning_mode ?? p.llm_provider.reasoning_mode ?? "provider_default");
      setAssistantReasoningMode(p.llm_provider.assistant_reasoning_mode ?? p.llm_provider.reasoning_mode ?? "provider_default");
      const storedAuth = p.llm_provider.openai_auth_mode;
      setOpenaiAuthModeState(storedAuth === "api_key" || storedAuth === "oauth" ? storedAuth : null);
      const storedXaiAuth = p.llm_provider.xai_auth_mode;
      setXaiAuthModeState(storedXaiAuth === "api_key" || storedXaiAuth === "oauth" ? storedXaiAuth : null);
      setOpenaiFastModeState(Boolean(p.llm_provider.openai_fast_mode));
      updateProviderDraft(nextProvider, nextBaseUrl, nextModel);
      setTranslationTargetState(p.translation_target ?? null);
      setTranslationHotkeyDisplay(p.translation_hotkey ? formatHotkeyForDisplay(p.translation_hotkey) : "");
      setCustomPromptState(p.custom_prompt ?? "");
      setPolishStructureLevelState(p.polish_structure_level ?? "off");
      setAssistantHotkeyDisplay(p.assistant_hotkey ? formatHotkeyForDisplay(p.assistant_hotkey) : "");
      setAssistantPromptState(p.assistant_system_prompt ?? "");
      setScreenContextEnabledState(Boolean(p.ai_polish_screen_context_enabled || p.assistant_screen_context_enabled));
      const nextVisionProvider = p.llm_provider.screen_vision_provider || DEFAULT_SCREEN_VISION_PROVIDER;
      setScreenVisionEnabled(Boolean(p.llm_provider.screen_vision_enabled));
      setScreenVisionProvider(nextVisionProvider);
      setScreenVisionModel(p.llm_provider.screen_vision_model || cps.find((c) => c.id === nextVisionProvider)?.model || findLlmPreset(nextVisionProvider).defaultModel || DEFAULT_SCREEN_VISION_MODEL);
      setWebSearchEnabledState(Boolean(p.web_search?.enabled));
      setWebSearchProviderState(p.web_search?.provider ?? "model_native");
      setWebSearchMaxResultsState(p.web_search?.max_results ?? 5);
      setValidationEnabled(Boolean(p.correction_validation_enabled));
      setValidationUseSeparateModel(Boolean(p.llm_provider.validation_use_separate_model));
      setValidationProvider(p.llm_provider.validation_provider ?? null);
      setValidationModel(p.llm_provider.validation_model ?? "");
      return p;
    } catch (error) {
      console.error("Failed to load user profile:", error);
      setProfileLoadError(true); setCorrectionModalOpen(false);
      return undefined;
    } finally { setProfileLoadPending(false); }
  }, [refreshAiPolishKey, updateProviderDraft]);

  const refreshProfileAndKeys = useCallback(async () => {
    const loadedProfile = await refreshProfile();
    if (!loadedProfile) return;
    const provider = resolveEffectiveAssistantProvider({
      assistantUseSeparateModel: Boolean(loadedProfile.llm_provider.assistant_use_separate_model),
      assistantProvider: loadedProfile.llm_provider.assistant_provider,
      llmProvider: loadedProfile.llm_provider.active,
      availableProviders: [...llmProviderOptions.map((o) => o.key), ...(loadedProfile.llm_provider.custom_providers ?? []).map((i) => i.id)],
    });
    assistantProviderRef.current = provider;
    void refreshAssistantKey(provider);
    void refreshOpenaiCodexOauthStatus();
    void refreshGrokBuildOauthStatus();
    void refreshScreenVisionKey(loadedProfile.llm_provider.screen_vision_provider || DEFAULT_SCREEN_VISION_PROVIDER);
    void refreshWebSearchKey(loadedProfile.web_search?.provider ?? "model_native");
  }, [refreshProfile, refreshAssistantKey, refreshGrokBuildOauthStatus, refreshOpenaiCodexOauthStatus, refreshScreenVisionKey, refreshWebSearchKey]);
  useEffect(() => { void refreshProfileAndKeys(); }, [refreshProfileAndKeys]);

  const sys = useSystemSettings({ inputMethod, profile, refreshProfile, refreshAiPolishKey });
  useEffect(() => {
    if (!assistantUsesOpenaiOauth || webSearchProvider !== "model_native") return;
    setWebSearchProviderState("exa");
    webSearchConfigSave.schedule(webSearchEnabled, "exa", webSearchMaxResults);
    if (picker.isOpen("webSearchProvider")) picker.close();
  }, [assistantUsesOpenaiOauth, picker, webSearchConfigSave, webSearchEnabled, webSearchMaxResults, webSearchProvider]);

  const engineLabel = useCallback((v: string) => {
    const opt = engineOptions.find((i) => i.key === v);
    return opt ? engineOptionLabel(opt, t) : v;
  }, [t]);
  const asr = useAsrEngineSettings({ engineLabel, retryModel });
  const dir = useModelDirectorySettings({ retryModel });
  const mic = useMicrophoneSettings({ active, closePicker: picker.close, isRecording });

  const handleResetHotkey = async () => {
    if (mainHotkeyCapture.saving) return;
    mainHotkeyCapture.cancelCapture();
    try { await setHotkey(DEFAULT_HOTKEY); toast.success(t("toast.hotkeyReset")); }
    catch (err) { toast.error(err instanceof Error ? err.message : t("toast.hotkeyResetFailed")); }
  };
  const handleClearHotkey = async (saveFn: (v: string | null) => Promise<unknown>, setDisplay: (v: string) => void, label: string, cancelCapture?: () => void) => {
    cancelCapture?.();
    try { await saveFn(null); setDisplay(""); toast.success(t("toast.hotkeyCleared", { label })); }
    catch (err) { toast.error(err instanceof Error ? err.message : t("toast.hotkeyClearFailed", { label })); }
  };

  useEffect(() => {
    setProviderSearch(""); setAiModelSearch(""); setAssistantModelSearch(""); setAssistantProviderSearch("");
    if (picker.active === "provider") providerSearchInputRef.current?.focus();
    else if (picker.active === "model") modelSearchInputRef.current?.focus();
    else if (picker.active === "assistantModel") assistantModelSearchInputRef.current?.focus();
  }, [picker.active]);

  const fetchPolishModels = useCallback((silent: boolean) => listAiModels(
    llmProvider, customBaseUrl.trim() || undefined, aiPolishApiKey.trim(), !silent,
    llmProvider === "openai" ? effectiveOpenaiAuthMode : undefined,
    llmProvider === "xai" ? effectiveXaiAuthModeValue : undefined,
  ), [aiPolishApiKey, customBaseUrl, effectiveOpenaiAuthMode, effectiveXaiAuthModeValue, llmProvider]);
  const fetchAssistantModels = useCallback((silent: boolean) => listAiModels(
    effectiveAssistantProvider,
    (assistantCustomProvider?.base_url ?? findLlmPreset(effectiveAssistantProvider).baseUrl) || undefined,
    assistantApiKeyState.trim(), !silent,
    effectiveAssistantProvider === "openai" ? effectiveOpenaiAuthMode : undefined,
    effectiveAssistantProvider === "xai" ? effectiveXaiAuthModeValue : undefined,
  ), [assistantApiKeyState, assistantCustomProvider, effectiveAssistantProvider, effectiveOpenaiAuthMode, effectiveXaiAuthModeValue]);
  const discovery = useModelDiscovery({
    polishModelsContext, polishHasAuth,
    polishMissingAuthMessage: t(llmProvider === "xai" ? "settings.apiKeyOrGrokLoginMissing" : "settings.apiKeyOrLoginMissing"),
    fetchPolishModels, assistantModelsContext, assistantHasAuth, assistantUseSeparateModel,
    assistantSharesPolishModels: effectiveAssistantProvider === llmProvider, fetchAssistantModels,
  });

  const handleAddHotWord = useCallback(() => {
    const word = newHotWord.trim();
    if (!word) return;
    addHotWord(word, 3).then(() => { setNewHotWord(""); void refreshProfile(); toast.success(t("toast.hotWordAdded", { word })); })
      .catch(() => toast.error(t("toast.hotWordAddFailed")));
  }, [newHotWord, refreshProfile, t]);

  const hotkeyStatusError = hotkeyError || hotkeyDiagnostic?.lastError || null;
  const selectedDeviceMissing = Boolean(mic.selectedInputDeviceName) && !mic.inputDevices.some((d) => d.name === mic.selectedInputDeviceName);
  const resolvePresetView = useCallback((id: string) => {
    const cp = customProviders.find((c) => c.id === id);
    if (cp) return { key: cp.id, label: cp.name, baseUrl: cp.base_url, defaultModel: cp.model, desc: cp.api_format === "anthropic" ? "Anthropic" : t("settings.openaiCompat") };
    const preset = findLlmPreset(id);
    return { ...preset, desc: t(preset.descKey) };
  }, [customProviders, t]);
  const currentLlmPreset = useMemo(() => resolvePresetView(resolveEffectiveProvider(llmProvider, customProviders)), [customProviders, llmProvider, resolvePresetView]);
  const currentAssistantPreset = useMemo(() => resolvePresetView(effectiveAssistantProvider), [effectiveAssistantProvider, resolvePresetView]);
  const assistantProviderDiffers = assistantUseSeparateModel && effectiveAssistantProvider !== llmProvider;

  const runOauthOp = async (setLoading: (v: boolean) => void, failKey: string, task: () => Promise<void>, onFinally?: () => Promise<void> | void) => {
    setLoading(true);
    try { await task(); }
    catch (err) { toast.error(err instanceof Error ? err.message : t(failKey)); }
    finally { await onFinally?.(); setLoading(false); }
  };
  const finalizeOpenaiCodexOauthLogin = useCallback(async (loginStatus: OpenaiCodexOauthStatus) => {
    setOpenaiCodexOauthStatus(loginStatus); setChatgptSelectedClientId(loginStatus.clientId ?? null);
    const refreshed = await refreshOpenaiCodexOauthStatus();
    if (refreshed.loggedIn) setOpenaiCodexOauthStatus(refreshed);
    if (llmProvider === "openai" && loginStatus.planUsageEnabled !== false) void discovery.refreshAiModels(true);
    if (effectiveAssistantProvider === "openai" && loginStatus.planUsageEnabled !== false) void discovery.refreshAssistantModels(true);
    setOpenaiCodexOauthDeviceCode(null); toast.success(t("toast.codexOauthLoginSuccess"));
  }, [discovery, effectiveAssistantProvider, llmProvider, refreshOpenaiCodexOauthStatus, t]);
  const finalizeGrokBuildOauthLogin = useCallback(async (loginStatus: GrokBuildOauthStatus) => {
    setGrokBuildOauthStatus(loginStatus);
    const refreshed = await refreshGrokBuildOauthStatus();
    if (refreshed.loggedIn) setGrokBuildOauthStatus(refreshed);
    if (llmProvider === "xai") void discovery.refreshAiModels(true);
    if (effectiveAssistantProvider === "xai") void discovery.refreshAssistantModels(true);
    setGrokBuildOauthDeviceCode(null); toast.success(t("toast.grokBuildOauthLoginSuccess"));
  }, [discovery, effectiveAssistantProvider, llmProvider, refreshGrokBuildOauthStatus, t]);

  const handleGrokBuildOauthLogin = useCallback(() => runOauthOp(setGrokBuildOauthLoading, "toast.grokBuildOauthLoginFailed", async () => {
    await finalizeGrokBuildOauthLogin(await loginGrokBuildOauth());
  }), [finalizeGrokBuildOauthLogin, t]);
  const handleGrokBuildOauthDeviceCodeStart = useCallback(() => runOauthOp(setGrokBuildOauthLoading, "toast.grokBuildOauthLoginFailed", async () => {
    setGrokBuildOauthDeviceCode(await startGrokBuildOauthDeviceCode()); toast.success(t("settings.grokBuildOauthDeviceCodeReady"));
  }), [t]);
  const handleGrokBuildOauthDeviceCodeComplete = useCallback(async () => {
    if (!grokBuildOauthDeviceCode) return;
    await runOauthOp(setGrokBuildOauthLoading, "toast.grokBuildOauthLoginFailed", async () => {
      await finalizeGrokBuildOauthLogin(await completeGrokBuildOauthDeviceCode(grokBuildOauthDeviceCode));
    });
  }, [finalizeGrokBuildOauthLogin, grokBuildOauthDeviceCode, t]);
  const handleGrokBuildOauthLogout = useCallback(() => runOauthOp(setGrokBuildOauthLoading, "toast.grokBuildOauthLogoutFailed", async () => {
    await logoutGrokBuildOauth();
    discovery.invalidateModels({ clearPolish: llmProvider === "xai", clearAssistant: effectiveAssistantProvider === "xai" });
    setGrokBuildOauthStatus({ loggedIn: false }); setGrokBuildOauthDeviceCode(null); toast.success(t("toast.grokBuildOauthLogoutSuccess"));
  }), [discovery, effectiveAssistantProvider, llmProvider, t]);

  const handleOpenaiCodexOauthLogin = useCallback(async () => {
    setOpenaiCodexOauthLoading(true);
    const knownIds = new Set(openaiCodexOauthStatus.savedAccounts?.map((a) => a.clientId));
    try { await finalizeOpenaiCodexOauthLogin(await loginOpenaiCodexOauth(chatgptLoginClientId || undefined, chatgptLoginClientId === "")); }
    catch (err) {
      toast.error(err instanceof Error ? err.message : t("toast.codexOauthLoginFailed"));
      const issued = (await refreshOpenaiCodexOauthStatus()).savedAccounts?.find((a) => !knownIds.has(a.clientId));
      if (issued) setChatgptSelectedClientId(issued.clientId);
    } finally { setOpenaiCodexOauthLoading(false); }
  }, [chatgptLoginClientId, finalizeOpenaiCodexOauthLogin, openaiCodexOauthStatus.savedAccounts, refreshOpenaiCodexOauthStatus, t]);
  const handleRemoveChatgptAccount = useCallback((clientId: string, accountPickerId: string) => runOauthOp(
    setOpenaiCodexOauthLoading, "settings.chatgptRemoveFailed",
    async () => { setOpenaiCodexOauthStatus(await removeChatgptAccount(clientId)); toast.success(t("settings.chatgptRemoveSuccess")); },
    async () => {
      const status = await refreshOpenaiCodexOauthStatus();
      if (openaiCodexOauthStatus.loggedIn && !status.loggedIn) {
        discovery.invalidateModels({ clearPolish: llmProvider === "openai", clearAssistant: effectiveAssistantProvider === "openai" });
      }
      setChatgptSelectedClientId((s) => s === clientId ? null : s);
      setChatgptAccountAction(null); setOpenaiCodexOauthDeviceCode(null); picker.close();
      if (!status.savedAccounts?.length) window.requestAnimationFrame(() => document.getElementById(`${accountPickerId}-sign-in`)?.focus());
    },
  ), [discovery, effectiveAssistantProvider, llmProvider, openaiCodexOauthStatus.loggedIn, picker, refreshOpenaiCodexOauthStatus, t]);
  const handleOpenaiCodexOauthDeviceCodeStart = useCallback(() => runOauthOp(setOpenaiCodexOauthLoading, "toast.codexOauthLoginFailed", async () => {
    setOpenaiCodexOauthDeviceCode(await startOpenaiCodexOauthDeviceCode()); toast.success(t("settings.codexOauthDeviceCodeReady"));
  }), [t]);
  const handleOpenaiCodexOauthDeviceCodeComplete = useCallback(async () => {
    if (!openaiCodexOauthDeviceCode) return;
    await runOauthOp(setOpenaiCodexOauthLoading, "toast.codexOauthLoginFailed", async () => {
      await finalizeOpenaiCodexOauthLogin(await completeOpenaiCodexOauthDeviceCode(openaiCodexOauthDeviceCode));
    });
  }, [finalizeOpenaiCodexOauthLogin, openaiCodexOauthDeviceCode, t]);
  const handleOpenaiCodexOauthLogout = useCallback(() => runOauthOp(
    setOpenaiCodexOauthLoading, "toast.codexOauthLogoutFailed",
    async () => {
      await logoutOpenaiCodexOauth();
      discovery.invalidateModels({ clearPolish: llmProvider === "openai", clearAssistant: effectiveAssistantProvider === "openai" });
      setOpenaiCodexOauthStatus({ loggedIn: false }); setOpenaiCodexOauthDeviceCode(null); toast.success(t("toast.codexOauthLogoutSuccess"));
    },
    async () => { await refreshOpenaiCodexOauthStatus(); setChatgptSelectedClientId(null); },
  ), [discovery, effectiveAssistantProvider, llmProvider, refreshOpenaiCodexOauthStatus, t]);

  const handleOpenaiFastModeToggle = useCallback((enabled: boolean) => {
    setOpenaiFastModeState(enabled);
    setOpenaiFastMode(enabled).catch(() => { setOpenaiFastModeState(!enabled); toast.error(t("toast.invokeFailed", { command: "set_openai_fast_mode" })); });
  }, [t]);
  const handleOpenaiAuthModeChange = useCallback((mode: OpenaiAuthMode) => {
    if (mode === effectiveOpenaiAuthMode && openaiAuthMode !== null) return;
    setOpenaiAuthModeState(mode); scheduleLlmConfigSave({ openaiAuthMode: mode });
  }, [effectiveOpenaiAuthMode, openaiAuthMode, scheduleLlmConfigSave]);
  const handleXaiAuthModeChange = useCallback((mode: XaiAuthMode) => {
    if (mode === effectiveXaiAuthModeValue && xaiAuthMode !== null) return;
    setXaiAuthModeState(mode); scheduleLlmConfigSave({ xaiAuthMode: mode });
  }, [effectiveXaiAuthModeValue, scheduleLlmConfigSave, xaiAuthMode]);

  const renderOpenaiAuthModeToggle = useCallback(() => (
    <AuthModeToggle
      label={t("settings.openaiAuthModeLabel")} mode={effectiveOpenaiAuthMode}
      apiKeyLabel={t("settings.openaiAuthModeApiKey")} oauthLabel={t("settings.openaiAuthModeOauth")}
      apiKeyHint={t("settings.openaiAuthModeApiKeyHint")} oauthHint={t("settings.openaiAuthModeOauthHint")}
      onChange={handleOpenaiAuthModeChange}
    />
  ), [effectiveOpenaiAuthMode, handleOpenaiAuthModeChange, t]);

  const renderOpenaiCodexOauthBlock = useCallback((
    scope: "polish" | "assistant", forceVisible = false,
    accountPickerId: "chatgptAccount" | "assistantChatgptAccount" | "selectionChatgptAccount" = scope === "polish" ? "chatgptAccount" : "assistantChatgptAccount",
  ) => {
    if (!(forceVisible || (scope === "polish" ? llmProvider === "openai" : effectiveAssistantProvider === "openai"))) return null;
    const loggedIn = openaiCodexOauthStatus.loggedIn;
    const summaryParts = [
      openaiCodexOauthStatus.email, openaiCodexOauthStatus.planType,
      !openaiCodexOauthStatus.email && openaiCodexOauthStatus.accountId ? t("settings.codexOauthAccountSummary", { accountId: openaiCodexOauthStatus.accountId }) : null,
    ].filter(Boolean);
    const selectedClientId = chatgptLoginClientId ?? "";
    const selectedAccount = openaiCodexOauthStatus.savedAccounts?.find((a) => a.clientId === selectedClientId);
    return (
      <OAuthActionBlock
        label={t("settings.codexOauthLabel")}
        hint={loggedIn ? t("settings.codexOauthConnectedHint", { summary: summaryParts.join(" · ") || "OpenAI" }) : t("settings.codexOauthHint")}
        signInId={`${accountPickerId}-sign-in`} loggedIn={loggedIn} loading={openaiCodexOauthLoading}
        workingLabel={t("settings.codexOauthWorking")} reauthLabel={t("settings.codexOauthReauth")} loginLabel={t("settings.codexOauthLogin")}
        deviceCodeLoginLabel={t("settings.codexOauthDeviceCodeLogin")} logoutLabel={t("settings.codexOauthLogout")}
        onLogin={() => { void handleOpenaiCodexOauthLogin(); }} onDeviceCodeStart={() => { void handleOpenaiCodexOauthDeviceCodeStart(); }}
        onLogout={() => { void handleOpenaiCodexOauthLogout(); }}
        deviceCode={openaiCodexOauthDeviceCode} deviceCodeReadyLabel={t("settings.codexOauthDeviceCodeReady")}
        deviceCodeContinueLabel={t("settings.codexOauthDeviceCodeContinue")} copyLabel={t("common.copy")}
        onDeviceCodeComplete={() => { void handleOpenaiCodexOauthDeviceCodeComplete(); }}
        extra={(
          <>
            {loggedIn && openaiCodexOauthStatus.planUsageEnabled === false && <p className="settings-hint" role="status">{t("settings.chatgptPlanPermissionMissing")}</p>}
            {(openaiCodexOauthStatus.savedAccounts?.length ?? 0) > 0 && (
              <div className="settings-column" style={{ gap: 6 }}>
                <span className="settings-option-desc">{t("settings.chatgptAccountPicker")}</span>
                <div className="picker-shell chatgpt-account-picker" ref={picker.setRef(accountPickerId)}>
                  <button type="button" className="picker-trigger" data-open={picker.isOpen(accountPickerId)} aria-haspopup="dialog" aria-expanded={picker.isExpanded(accountPickerId)} aria-label={t("settings.chatgptAccountPicker")}
                    onClick={() => { setChatgptAccountAction(null); picker.toggle(accountPickerId); }} disabled={openaiCodexOauthLoading}>
                    <span className="picker-trigger-copy">
                      <strong>{selectedAccount?.email || selectedAccount?.clientId || t("settings.chatgptAddAccount")}</strong>
                      {selectedAccount?.email ? <span>{selectedAccount.clientId.slice(-8)}</span> : null}
                      {selectedAccount?.pending ? <span>{t("settings.chatgptPendingSignIn")}</span> : null}
                    </span>
                    <ChevronsUpDown size={14} className="icon-tertiary" />
                  </button>
                  {picker.isOpen(accountPickerId) && (
                    <div className={picker.popoverClass(accountPickerId)} role="dialog" aria-label={t("settings.chatgptAccountPicker")} aria-hidden={!picker.isExpanded(accountPickerId)} inert={!picker.isExpanded(accountPickerId)}>
                      <div className="picker-list">
                        {openaiCodexOauthStatus.savedAccounts?.map((account, index) => {
                          const actionOpen = chatgptAccountAction?.pickerId === accountPickerId && chatgptAccountAction.clientId === account.clientId;
                          return (
                            <div key={account.clientId} className="chatgpt-account-row">
                              <button type="button" className="picker-option chatgpt-account-select" data-active={account.clientId === selectedClientId} aria-pressed={account.clientId === selectedClientId} disabled={openaiCodexOauthLoading}
                                onClick={() => { setChatgptSelectedClientId(account.clientId); picker.close(); }}>
                                <span className="picker-option-copy">
                                  <strong>{account.email || account.clientId}</strong>
                                  {account.email ? <span>{account.clientId.slice(-8)}</span> : null}
                                  {account.pending ? <span>{t("settings.chatgptPendingSignIn")}</span> : null}
                                </span>
                              </button>
                              <button type="button" className="btn-ghost chatgpt-account-more"
                                aria-label={t("settings.chatgptAccountActions", { account: `${account.email || account.clientId} · ${account.clientId.slice(-8)}` })}
                                aria-expanded={actionOpen} aria-controls={`${accountPickerId}-actions-${index}`} disabled={openaiCodexOauthLoading}
                                onClick={() => setChatgptAccountAction((cur) => cur?.pickerId === accountPickerId && cur.clientId === account.clientId ? null : { pickerId: accountPickerId, clientId: account.clientId })}>
                                <Ellipsis size={16} />
                              </button>
                              {actionOpen && (
                                <div id={`${accountPickerId}-actions-${index}`} className="chatgpt-account-actions" ref={(el) => { el?.scrollIntoView?.({ block: "nearest" }); }}>
                                  <p className="settings-hint">{t(openaiCodexOauthStatus.clientId === account.clientId ? "settings.chatgptRemoveActiveHint" : "settings.chatgptRemoveHint")}</p>
                                  <button type="button" className="btn-ghost btn-ghost-sm chatgpt-account-remove" disabled={openaiCodexOauthLoading} onClick={() => { void handleRemoveChatgptAccount(account.clientId, accountPickerId); }}>
                                    <Trash2 size={14} /> {t("settings.chatgptRemoveAccount")}
                                  </button>
                                </div>
                              )}
                            </div>
                          );
                        })}
                        <button type="button" className="picker-option" data-active={selectedClientId === ""} aria-pressed={selectedClientId === ""} disabled={openaiCodexOauthLoading}
                          onClick={() => { setChatgptSelectedClientId(""); picker.close(); }}>
                          <span className="picker-option-copy"><strong><Plus size={12} /> {t("settings.chatgptAddAccount")}</strong></span>
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              </div>
            )}
          </>
        )}
        footer={shouldShowFastModeToggle({ scope, loggedIn, authMode: effectiveOpenaiAuthMode, llmProvider, effectiveAssistantProvider }) ? (
          <div className="settings-row" style={{ gap: 8, alignItems: "center", marginTop: 4 }}>
            <div className="settings-column" style={{ gap: 2, flex: 1 }}>
              <span className="permission-label">{t("settings.fastModeLabel")}</span>
              <span className="settings-hint" style={{ margin: 0 }}>{t("settings.fastModeHint")}</span>
            </div>
            <ToggleSwitch checked={openaiFastMode} label={t("settings.fastModeLabel")} style={{ flexShrink: 0 }} onClick={() => handleOpenaiFastModeToggle(!openaiFastMode)} />
          </div>
        ) : null}
      />
    );
  }, [chatgptAccountAction, chatgptLoginClientId, effectiveAssistantProvider, effectiveOpenaiAuthMode, handleOpenaiCodexOauthDeviceCodeComplete, handleOpenaiCodexOauthDeviceCodeStart, handleOpenaiCodexOauthLogin, handleOpenaiCodexOauthLogout, handleOpenaiFastModeToggle, handleRemoveChatgptAccount, llmProvider, openaiCodexOauthDeviceCode, openaiCodexOauthLoading, openaiCodexOauthStatus, openaiFastMode, picker, t]);

  const renderXaiAuthModeToggle = useCallback(() => (
    <AuthModeToggle
      label={t("settings.xaiAuthModeLabel")} mode={effectiveXaiAuthModeValue}
      apiKeyLabel={t("settings.xaiAuthModeApiKey")} oauthLabel={t("settings.xaiAuthModeOauth")}
      apiKeyHint={t("settings.xaiAuthModeApiKeyHint")} oauthHint={t("settings.xaiAuthModeOauthHint")}
      onChange={handleXaiAuthModeChange}
    />
  ), [effectiveXaiAuthModeValue, handleXaiAuthModeChange, t]);

  const renderGrokBuildOauthBlock = useCallback((scope: "polish" | "assistant", forceVisible = false) => {
    if (!(forceVisible || (scope === "polish" ? shouldShowGrokBuildAuth(llmProvider) : shouldShowGrokBuildAuth(effectiveAssistantProvider)))) return null;
    const summaryParts = [grokBuildOauthStatus.email, grokBuildOauthStatus.planType, grokBuildOauthStatus.accountId].filter(Boolean);
    return (
      <OAuthActionBlock
        label={t("settings.grokBuildOauthLabel")}
        hint={grokBuildOauthStatus.loggedIn ? t("settings.grokBuildOauthConnectedHint", { summary: summaryParts.join(" · ") || "xAI" }) : t("settings.grokBuildOauthHint")}
        loggedIn={grokBuildOauthStatus.loggedIn} loading={grokBuildOauthLoading}
        workingLabel={t("settings.grokBuildOauthWorking")} reauthLabel={t("settings.grokBuildOauthReauth")} loginLabel={t("settings.grokBuildOauthLogin")}
        deviceCodeLoginLabel={t("settings.grokBuildOauthDeviceCodeLogin")} logoutLabel={t("settings.grokBuildOauthLogout")}
        onLogin={() => { void handleGrokBuildOauthLogin(); }} onDeviceCodeStart={() => { void handleGrokBuildOauthDeviceCodeStart(); }}
        onLogout={() => { void handleGrokBuildOauthLogout(); }}
        deviceCode={grokBuildOauthDeviceCode ? { verificationUrl: grokBuildOauthDeviceCode.verificationUrl, userCode: grokBuildOauthDeviceCode.userCode } : null}
        deviceCodeReadyLabel={t("settings.grokBuildOauthDeviceCodeReady")}
        deviceCodeContinueLabel={t("settings.grokBuildOauthDeviceCodeContinue")} copyLabel={t("common.copy")}
        onDeviceCodeComplete={() => { void handleGrokBuildOauthDeviceCodeComplete(); }}
      />
    );
  }, [effectiveAssistantProvider, grokBuildOauthDeviceCode, grokBuildOauthLoading, grokBuildOauthStatus, handleGrokBuildOauthDeviceCodeComplete, handleGrokBuildOauthDeviceCodeStart, handleGrokBuildOauthLogin, handleGrokBuildOauthLogout, llmProvider, t]);

  const allProviderOptions = useMemo(() => [
    ...llmProviderOptions.map((o) => ({ key: o.key, label: o.label, desc: t(o.descKey), baseUrl: o.baseUrl, isCustom: false as const })),
    ...customProviders.map((cp) => ({ key: cp.id, label: cp.name, desc: cp.api_format === "anthropic" ? "Anthropic" : t("settings.openaiCompat"), baseUrl: cp.base_url, isCustom: true as const })),
  ], [customProviders, t]);
  const filteredProviderOptions = useMemo(() => filterProviders(allProviderOptions, providerSearch), [allProviderOptions, providerSearch]);
  const filteredAssistantProviderOptions = useMemo(() => filterProviders(allProviderOptions, assistantProviderSearch), [allProviderOptions, assistantProviderSearch]);
  const filteredAiModels = useMemo(() => filterModels(discovery.aiModels, aiModelSearch), [discovery.aiModels, aiModelSearch]);
  const effectiveAssistantModels = assistantProviderDiffers ? discovery.assistantModels : discovery.aiModels;
  const filteredAssistantModels = useMemo(() => filterModels(effectiveAssistantModels, assistantModelSearch), [effectiveAssistantModels, assistantModelSearch]);
  const selectedAiModel = discovery.aiModels.find((m) => m.id === customModel);
  const selectedAssistantAiModel = effectiveAssistantModels.find((m) => m.id === assistantModel);

  const handleProviderSelect = useCallback(async (nextProvider: string) => {
    if (nextProvider === llmProvider) { picker.close(); setProviderSearch(""); return; }
    updateProviderDraft(llmProvider, customBaseUrl, customModel);
    void assistantKeySave.flush(); void aiPolishKeySave.flush(); llmConfigSave.cancel();
    const nextDraft = resolveProviderDraft(nextProvider);
    const nextAssistantModel = resolveAssistantModelForPolishProviderChange({
      assistantUseSeparateModel, assistantProviderToPersist, savedAssistantModel: assistantModel,
      nextPolishModel: nextDraft.model, assistantDefaultModel: currentAssistantPreset.defaultModel,
    });
    polishProviderRef.current = nextProvider;
    setLlmProvider(nextProvider); void refreshAiPolishKey(nextProvider);
    setCustomBaseUrl(nextDraft.baseUrl); setCustomModel(nextDraft.model); setAssistantModel(nextAssistantModel);
    if (!assistantUseSeparateModel) setAssistantProviderState("");
    updateProviderDraft(nextProvider, nextDraft.baseUrl, nextDraft.model);
    picker.close(); setProviderSearch(""); setAiModelSearch(""); setAssistantModelSearch("");
    scheduleLlmConfigSave({ provider: nextProvider, baseUrl: nextDraft.baseUrl, model: nextDraft.model, assistantModel: nextAssistantModel });
    await llmConfigSave.flush();
    if (polishProviderRef.current === nextProvider && !assistantUseSeparateModel) {
      assistantProviderRef.current = nextProvider; await refreshAssistantKey(nextProvider);
    }
  }, [assistantProviderToPersist, customBaseUrl, customModel, currentAssistantPreset, llmProvider, assistantUseSeparateModel, assistantModel, aiPolishKeySave, assistantKeySave, llmConfigSave, picker, refreshAiPolishKey, refreshAssistantKey, resolveProviderDraft, scheduleLlmConfigSave, updateProviderDraft]);

  const handleModelSelect = useCallback((nextModel: string) => {
    const normalized = resolveModelId(nextModel, discovery.aiModels);
    if (!normalized) return;
    const nextAssistantModel = resolveAssistantModelState({
      assistantUseSeparateModel, savedAssistantModel: assistantModel, polishModel: normalized, assistantDefaultModel: normalized,
    });
    setCustomModel(normalized); updateProviderDraft(llmProvider, customBaseUrl, normalized);
    scheduleLlmConfigSave({ model: normalized, assistantModel: nextAssistantModel });
    picker.close(); setAiModelSearch("");
    if (!assistantUseSeparateModel) setAssistantModel(normalized);
  }, [discovery.aiModels, assistantModel, assistantUseSeparateModel, customBaseUrl, llmProvider, picker, scheduleLlmConfigSave, updateProviderDraft]);

  const handleAssistantModelToggle = useCallback((enabled: boolean) => {
    void assistantKeySave.flush(); setAssistantUseSeparateModel(enabled); picker.close();
    const next = resolveAssistantModelToggleState({
      enabled, previousAssistantUseSeparateModel: assistantUseSeparateModel, assistantProvider,
      availableProviders: availableLlmProviders, savedAssistantModel: assistantModel, polishModel: customModel,
      assistantDefaultModel: currentAssistantPreset.defaultModel,
    });
    setAssistantModel(next.assistantModel); setAssistantProviderState(next.assistantProviderState);
    scheduleLlmConfigSave({ assistantUseSeparateModel: enabled, assistantModel: next.assistantModel, assistantProvider: next.assistantProviderToPersist });
    if (enabled) { const p = next.assistantProviderToPersist || llmProvider; assistantProviderRef.current = p; void refreshAssistantKey(p); }
  }, [assistantKeySave, assistantModel, assistantProvider, assistantUseSeparateModel, availableLlmProviders, currentAssistantPreset.defaultModel, customModel, llmProvider, picker, refreshAssistantKey, scheduleLlmConfigSave]);

  const handleAssistantProviderSelect = useCallback(async (nextProvider: string) => {
    if (nextProvider === assistantProvider) { picker.close(); setAssistantProviderSearch(""); return; }
    const nextDefault = customProviders.find((p) => p.id === nextProvider)?.model ?? findLlmPreset(nextProvider).defaultModel;
    const nextAssistantModel = resolveAssistantModelForProviderChange({
      nextAssistantProvider: nextProvider, polishProvider: llmProvider, polishModel: customModel, nextProviderDefaultModel: nextDefault,
    });
    void assistantKeySave.flush(); llmConfigSave.cancel();
    setAssistantProviderState(nextProvider); setAssistantModel(nextAssistantModel);
    picker.close(); setAssistantProviderSearch("");
    scheduleLlmConfigSave({ assistantUseSeparateModel: true, assistantModel: nextAssistantModel, assistantProvider: nextProvider });
    void llmConfigSave.flush();
    assistantProviderRef.current = nextProvider; void refreshAssistantKey(nextProvider);
  }, [assistantKeySave, assistantProvider, customModel, customProviders, llmConfigSave, llmProvider, picker, refreshAssistantKey, scheduleLlmConfigSave]);

  const handleAssistantModelSelect = useCallback((nextModel: string) => {
    const normalized = resolveModelId(nextModel, effectiveAssistantModels);
    if (!normalized) return;
    setAssistantModel(normalized); picker.close(); setAssistantModelSearch("");
    scheduleLlmConfigSave({ assistantUseSeparateModel: true, assistantModel: normalized });
  }, [effectiveAssistantModels, picker, scheduleLlmConfigSave]);

  const handleTranslationSelect = useCallback(async (target: string | null) => {
    setTranslationTargetState(target);
    try {
      if (await setTranslationTarget(target)) {
        setAiPolishEnabled(true); writeLocalStorage(AI_POLISH_ENABLED_KEY, "true"); toast.success(t("toast.translationAutoPolish"));
      }
    } catch { toast.error(t("toast.translationSaveFailed")); }
  }, [t]);

  const polishReasoningProbeTarget = useMemo(() => {
    const preset = findLlmPreset(llmProvider);
    return resolveLlmReasoningProbeTarget({ provider: llmProvider, customBaseUrl, customModel, customProviders, defaults: { baseUrl: preset.baseUrl, model: preset.defaultModel } });
  }, [customBaseUrl, customModel, customProviders, llmProvider]);
  const assistantReasoningProbeTarget = useMemo(() => {
    const preset = findLlmPreset(effectiveAssistantProvider);
    return resolveAssistantLlmReasoningProbeTarget({
      assistantUseSeparateModel, polishTarget: polishReasoningProbeTarget, llmProvider, effectiveAssistantProvider,
      assistantModel, customBaseUrl, customModel, customProviders, defaults: { baseUrl: preset.baseUrl, model: preset.defaultModel },
    });
  }, [assistantModel, assistantUseSeparateModel, customBaseUrl, customModel, customProviders, effectiveAssistantProvider, llmProvider, polishReasoningProbeTarget]);

  const polishConnection: ModelConnectionRequest = {
    target: "polish", provider: llmProvider, baseUrl: polishReasoningProbeTarget.baseUrl, model: polishReasoningProbeTarget.model,
    apiKey: polishManualApiKey, reasoningMode: polishReasoningMode, openaiAuthMode: effectiveOpenaiAuthMode, xaiAuthMode: effectiveXaiAuthModeValue,
  };
  const polishReasoningSupport = useReasoningSupport(polishReasoningProbeTarget, polishReasoningMode, t("model.reasoningDetecting"), t("model.reasoningUnavailable"));
  const assistantReasoningSupport = useReasoningSupport(assistantReasoningProbeTarget, assistantReasoningMode, t("model.reasoningDetecting"), t("model.reasoningUnavailable"));
  const reasoningHint = (support: LlmReasoningSupport, mode: LlmReasoningMode) =>
    !support.supported && mode !== "provider_default" ? support.summary + t("model.reasoningFallback") : support.summary;
  const polishReasoningModeDisabled = !polishReasoningSupport.supported && polishReasoningMode === "provider_default";
  const assistantReasoningModeDisabled = !assistantReasoningSupport.supported && assistantReasoningMode === "provider_default";
  const polishReasoningModeHint = reasoningHint(polishReasoningSupport, polishReasoningMode);
  const assistantReasoningModeHint = reasoningHint(assistantReasoningSupport, assistantReasoningMode);
  const selectedPolishReasoningOption = findReasoningModeOption(polishReasoningMode);
  const selectedAssistantReasoningOption = findReasoningModeOption(assistantReasoningMode);
  const selectedRecordingModeOption = recordingModeOptions.find((o) => o.key === recordingMode) ?? recordingModeOptions[0];
  const availableWebSearchProviderOptions = useMemo(
    () => assistantUsesOpenaiOauth ? webSearchProviderOptions.filter((o) => o.key !== "model_native") : webSearchProviderOptions,
    [assistantUsesOpenaiOauth],
  );
  const selectedWebSearchProviderOption = availableWebSearchProviderOptions.find((o) => o.key === webSearchProvider) ?? availableWebSearchProviderOptions[0];
  const assistantAuthSourceHint = effectiveAssistantProvider !== "openai" ? null
    : assistantApiKeyState.trim() ? t("settings.assistantAuthSourceAssistantKey")
    : effectiveAssistantProvider === llmProvider && aiPolishApiKey.trim() ? t("settings.assistantAuthSourceSharedKey")
    : assistantUsesOpenaiOauth ? t("settings.assistantAuthSourceOauth") : t("settings.assistantAuthSourceNone");
  const selectedInputDeviceOption = useMemo(() => {
    if (!mic.selectedInputDeviceName) {
      const def = mic.inputDevices.find((d) => d.isDefault);
      return { label: t("settings.followSystemMic"), desc: def ? t("settings.currentDefault", { name: def.name }) : t("settings.autoUseDefault") };
    }
    const activeDev = mic.inputDevices.find((d) => d.name === mic.selectedInputDeviceName);
    return activeDev
      ? { label: activeDev.name, desc: activeDev.isDefault ? t("settings.alsoSystemDefault") : t("settings.fixedMic") }
      : { label: mic.selectedInputDeviceName, desc: t("settings.deviceUnavailable") };
  }, [mic.inputDevices, mic.selectedInputDeviceName, t]);

  const configureJev = () => {
    const el = document.getElementById("jev-settings");
    el?.scrollIntoView({ block: "center", behavior: "instant" });
    el?.focus({ preventScroll: true });
  };
  const handleProcessingMode = async (kind: "polish" | "screen" | "search", mode: ContextMode) => {
    if (modeSavingRef.current) return;
    modeSavingRef.current = true; setModeSaving(true);
    try {
      if (kind === "polish") { await aiPolishKeySave.flush(); await setPolishMode(mode); setAiPolishEnabled(mode !== "off"); writeLocalStorage(AI_POLISH_ENABLED_KEY, String(mode !== "off")); }
      else if (kind === "screen") { await setScreenContextMode(mode); setScreenContextEnabledState(mode !== "off"); }
      else { await webSearchConfigSave.flush(); await setWebSearchMode(mode); setWebSearchEnabledState(mode !== "off"); }
      await refreshProfile();
    } catch { toast.error(t("settings.processingModeSaveFailed")); }
    finally { modeSavingRef.current = false; setModeSaving(false); }
  };
  const handleScreenVisionToggle = (enabled: boolean) => {
    const prev = screenVisionEnabled; setScreenVisionEnabled(enabled);
    setScreenVisionConfig(enabled, screenVisionProvider, screenVisionModel).catch(() => { setScreenVisionEnabled(prev); toast.error(t("toast.screenVisionSaveFailed")); });
  };
  const handleScreenVisionProviderChange = (provider: string) => {
    const nextModel = customProviders.find((i) => i.id === provider)?.model || findLlmPreset(provider).defaultModel || DEFAULT_SCREEN_VISION_MODEL;
    const [prevProvider, prevModel] = [screenVisionProvider, screenVisionModel];
    void screenVisionKeySave.flush(); setScreenVisionProvider(provider); setScreenVisionModel(nextModel); void refreshScreenVisionKey(provider);
    setScreenVisionConfig(screenVisionEnabled, provider, nextModel).catch(() => {
      setScreenVisionProvider(prevProvider); setScreenVisionModel(prevModel); void refreshScreenVisionKey(prevProvider); toast.error(t("toast.screenVisionSaveFailed"));
    });
  };
  const saveVisionModel = (model: string) => {
    setScreenVisionModel(model);
    setScreenVisionConfig(screenVisionEnabled, screenVisionProvider, model).catch(() => { toast.error(t("toast.screenVisionSaveFailed")); });
  };
  const handleScreenVisionModelBlur = () => {
    const normalized = screenVisionModel.trim();
    if (!normalized) {
      setScreenVisionModel(customProviders.find((i) => i.id === screenVisionProvider)?.model || findLlmPreset(screenVisionProvider).defaultModel || DEFAULT_SCREEN_VISION_MODEL);
      toast.error(t("toast.screenVisionModelRequired"));
      return;
    }
    saveVisionModel(normalized);
  };
  const handlePolishStructureLevelChange = (level: PolishStructureLevel) => {
    const prev = polishStructureLevel; const saveId = ++polishStructureSaveIdRef.current; setPolishStructureLevelState(level);
    setPolishStructureLevel(level).catch(() => { if (polishStructureSaveIdRef.current === saveId) { setPolishStructureLevelState(prev); toast.error(t("toast.polishStructureSaveFailed")); } });
  };
  const currentEngineOpt = engineOptions.find((o) => o.key === asr.engine) ?? engineOptions[0];
  const CurrentEngineIcon = currentEngineOpt.icon;
  const currentEngineTags = asrCapabilityTagKeys(currentEngineOpt.key);

  return (
    <div className="page-root">
      <TitleBar
        title={t("settings.title")}
        leftAction={<button aria-label={t("common.back")} className="icon-btn plain" onClick={() => onNavigate("main")}><ArrowLeft size={14} strokeWidth={1.5} /></button>}
        rightActions={(
          <>
            <button aria-label={t("common.minimize")} className="icon-btn" onClick={() => getCurrentWindow().minimize()}><Minus size={12} strokeWidth={1.5} /></button>
            <button aria-label={t("common.close")} className="icon-btn" onClick={() => hideMainWindow()}><X size={12} strokeWidth={1.5} /></button>
          </>
        )}
      />

      <div className={`page-content ${animClass}`.trim()} style={{ display: "flex", flexDirection: "column", flex: 1, minHeight: 0, overflow: "hidden" }}>
        {!settingsReady ? (
          <div className="settings-content settings-load-state" role={profileLoadError ? "alert" : "status"}>
            {profileLoadError ? (
              <>
                <AlertTriangle size={20} aria-hidden="true" />
                <p>{t("settings.profileLoadFailed")}</p>
                <button className="btn-ghost" type="button" disabled={profileLoadPending} onClick={() => void refreshProfileAndKeys()}>{t("common.retry")}</button>
              </>
            ) : <p>{t("common.loading")}</p>}
          </div>
        ) : (
          <>
            <nav className="settings-nav" ref={navScrollRef}>
              {navIndicatorStyle && (
                <div className="settings-nav-indicator" style={{ transform: `translateX(${navIndicatorStyle.left}px) scaleX(${navIndicatorStyle.width})`, width: 1 }} />
              )}
              {navSections.map(({ id, labelKey }) => (
                <button key={id} type="button" className="settings-nav-tab" data-active={activeNavSection === id} data-nav-tab={id} onClick={() => handleNavClick(id)}>
                  {t(labelKey)}
                </button>
              ))}
            </nav>

            <div className="settings-content" ref={settingsContentRef} style={{ padding: `16px ${PADDING}px 16px` }}>
              <div className="settings-sections">
                <AppearanceSettingsSection picker={{
                  isOpen: picker.isOpen("language"), isExpanded: picker.isExpanded("language"),
                  toggle: () => picker.toggle("language"), close: picker.close, setRef: picker.setRef("language"), popoverClass: picker.popoverClass("language"),
                }} />

                <section className="settings-card" data-nav-id="engine" style={{ position: "relative", zIndex: (picker.isOpen("engine") || picker.isOpen("alibabaModel")) ? 8 : "auto" }}>
                  <div className="settings-section-header"><AudioLines size={15} className="icon-accent" /><h2 className="settings-section-title">{t("settings.engine")}</h2></div>
                  {asr.asrConfigError && (
                    <div className="settings-row" role="alert" style={{ gap: 8 }}>
                      <span className="settings-option-desc" style={{ flex: 1 }}>{t("settings.asrConfigReadFailed")}</span>
                      <button className="theme-btn theme-btn-xs" type="button" disabled={asr.engineLoading || asr.onlineAsrRegionLoading || asr.asrConfigRetrying} onClick={() => void asr.retryAsrConfig()}>{t("common.retry")}</button>
                    </div>
                  )}
                  <OptionPicker
                    binding={bindPicker(picker, "engine")} shellClassName="" shellStyle={{ position: "relative" }}
                    ariaLabel={t("settings.engine")} triggerDisabled={asr.engineLoading || asr.onlineAsrRegionLoading}
                    triggerContent={(
                      <span style={{ display: "flex", alignItems: "center", gap: 10, minWidth: 0 }}>
                        <CurrentEngineIcon size={18} strokeWidth={1.5} style={{ flexShrink: 0, color: "var(--color-accent)" }} />
                        <span className="picker-trigger-copy">
                          <strong>{engineOptionLabel(currentEngineOpt, t)}</strong>
                          <span>
                            {formatAsrEngineDescription(currentEngineOpt.key, t(currentEngineOpt.descKey))}
                            {currentEngineTags.length > 0 && <span className="asr-capability-tags">{currentEngineTags.map((k) => <span key={k} className="asr-capability-tag">{t(k)}</span>)}</span>}
                          </span>
                        </span>
                      </span>
                    )}
                  >
                    {engineOptions.map((option) => {
                      const Icon = option.icon;
                      const tags = asrCapabilityTagKeys(option.key);
                      return (
                        <button key={option.key} type="button" className="picker-option" data-active={asr.engine === option.key} disabled={asr.engineLoading || asr.onlineAsrRegionLoading}
                          onClick={() => { picker.close(); void asr.handleEngineSwitch(option.key); }}>
                          <span style={{ display: "flex", alignItems: "center", gap: 10, flex: 1, minWidth: 0 }}>
                            <Icon size={16} strokeWidth={1.5} style={{ flexShrink: 0 }} />
                            <span className="picker-option-copy">
                              <strong>{engineOptionLabel(option, t)}</strong>
                              <span>{formatAsrEngineDescription(option.key, t(option.descKey))}</span>
                              {tags.length > 0 && <span className="asr-capability-tags">{tags.map((k) => <span key={k} className="asr-capability-tag">{t(k)}</span>)}</span>}
                            </span>
                          </span>
                        </button>
                      );
                    })}
                  </OptionPicker>
                  <GpuIdleUnloadControl />
                  <ModelConnectionTest
                    disabled={asr.engineLoading || asr.onlineAsrRegionLoading || isRecording || (isOnlineEngineKey(asr.engine) && !asr.onlineAsrKeyReady)}
                    request={{ target: "asr", engine: asr.engine, model: asr.engine === "alibaba-asr" ? asr.alibabaAsrModel : asr.engine, ...(isOnlineEngineKey(asr.engine) ? { baseUrl: asr.onlineAsrUrl, apiKey: asr.onlineAsrApiKey } : {}) }}
                  />
                  {!isOnlineEngineKey(asr.engine) && <AudioProcessingControl />}
                  <SettingsReveal open={asr.engine === "confucius4-r2t2" && !!profile} gap={10}>
                    {profile && <R2T2SettingsSection profile={profile} onSaved={() => { void refreshProfile(); }} />}
                  </SettingsReveal>
                  {isOnlineEngineKey(asr.engine) ? (
                    <div className="settings-inline-panel" style={{ marginTop: 8 }}>
                      <div className="settings-column" style={{ gap: 4 }}>
                        <span className="settings-option-desc">{t("settings.apiEndpoint")}</span>
                        <div className="settings-row" style={{ gap: 6 }}>
                          {([["international", "settings.international"], ["domestic", "settings.domestic"]] as const).map(([region, labelKey]) => (
                            <button key={region} type="button" disabled={asr.engineLoading || asr.onlineAsrRegionLoading || !asr.onlineAsrEndpointReady}
                              className={`theme-btn${asr.onlineAsrEndpointReady && asr.onlineAsrRegion === region ? " active" : ""}`}
                              onClick={() => { void asr.handleOnlineAsrRegionChange(region); }} style={{ flex: 1 }}>
                              {t(labelKey)}
                            </button>
                          ))}
                        </div>
                        {asr.onlineAsrUrl && <span className="settings-option-desc" style={{ fontSize: 11, color: "var(--color-text-tertiary)" }}>{asr.onlineAsrUrl}</span>}
                      </div>
                      {asr.engine === "alibaba-asr" && asr.alibabaAsrModels.length > 0 && (
                        <div className="settings-column" style={{ gap: 4 }}>
                          <div className="settings-row" style={{ gap: 6, alignItems: "center" }}>
                            <span className="settings-option-desc" style={{ flex: 1 }}>
                              {t("settings.alibabaModelLabel")}
                              <span style={{ marginLeft: 6, fontSize: 11, color: "var(--color-text-tertiary)" }}>
                                {asr.alibabaAsrModelsLoading ? t("settings.alibabaModelsLoading") : asr.alibabaAsrModelsSource === "live" ? t("settings.alibabaModelsLive", { count: asr.alibabaAsrModels.length }) : t("settings.alibabaModelsFallback")}
                              </span>
                            </span>
                            <button type="button" className="theme-btn theme-btn-xs" disabled={asr.alibabaAsrModelsLoading || !asr.alibabaHasKey} onClick={() => { void asr.refreshAlibabaModels(); }} aria-label={t("settings.alibabaModelsRefresh")}>
                              <RotateCcw size={11} />{t("settings.alibabaModelsRefresh")}
                            </button>
                          </div>
                          <OptionPicker
                            binding={bindPicker(picker, "alibabaModel")} shellClassName="" shellStyle={{ position: "relative" }} chevronSize={13}
                            ariaLabel={t("settings.alibabaModelLabel")}
                            triggerContent={<span style={{ fontFamily: "var(--font-mono, monospace)", fontSize: 12, color: "var(--color-text-primary)" }}>{asr.alibabaAsrModel}</span>}
                          >
                            {asr.alibabaAsrModels.map((m) => (
                              <button key={m} type="button" className="picker-option" data-active={asr.alibabaAsrModel === m} onClick={() => { picker.close(); void asr.handleAlibabaAsrModelSelect(m); }}>
                                <strong style={{ fontSize: 12, fontFamily: "var(--font-mono, monospace)" }}>{m}</strong>
                              </button>
                            ))}
                          </OptionPicker>
                        </div>
                      )}
                      <fieldset disabled={asr.engineLoading || asr.onlineAsrRegionLoading || !asr.onlineAsrKeyReady} className="settings-column" style={{ gap: 4, border: 0, padding: 0, margin: 0, minWidth: 0 }}>
                        <span className="settings-option-desc">{t("settings.apiKey")}</span>
                        <SecretInput value={asr.onlineAsrApiKey} placeholder={t(asr.engine === "alibaba-asr" ? "settings.alibabaApiKeyPlaceholder" : "settings.glmApiKeyPlaceholder")} ariaLabelShow={t("settings.showApiKey")} ariaLabelHide={t("settings.hideApiKey")} onChange={asr.handleOnlineAsrApiKeyChange} />
                      </fieldset>
                    </div>
                  ) : (
                    <div className="settings-column" style={{ gap: 6, marginTop: 8 }}>
                      <div className="settings-row" style={{ gap: 6, alignItems: "center" }}>
                        <HardDrive size={13} className="icon-tertiary" style={{ flexShrink: 0 }} />
                        <span className="settings-option-desc" style={{ flex: 1 }}>{t("settings.modelStorageDir")}</span>
                        {dir.modelsDirCustom && <button className="theme-btn theme-btn-xs" disabled={dir.modelsDirMigrating} onClick={() => { void dir.handleRestoreDefaultModelsDir(); }}><RotateCcw size={11} />{t("settings.restoreDefault")}</button>}
                        <button className="theme-btn theme-btn-xs" disabled={dir.modelsDirMigrating} onClick={() => { void dir.handleChooseModelsDir(); }}>
                          <FolderOpen size={11} />{dir.modelsDirMigrating ? (dir.modelsMigrateMsg || t("settings.migrating")) : t("common.change")}
                        </button>
                      </div>
                      <span className="settings-option-desc" style={{ fontSize: 11, color: "var(--color-text-tertiary)", wordBreak: "break-all", userSelect: "text" }}>{dir.modelsDir || t("common.loading")}</span>
                    </div>
                  )}
                </section>

                <section className="settings-card" data-nav-id="hotkey" style={{ position: "relative", zIndex: picker.isOpen("recordingMode") ? 9 : "auto" }}>
                  <div className="settings-section-header"><Keyboard size={15} className="icon-accent" /><h2 className="settings-section-title">{t("settings.hotkeySection")}</h2></div>
                  <div className="settings-column">
                    <div className="settings-row" style={{ alignItems: "center", gap: 10 }}>
                      <button className="theme-btn hotkey-capture-btn" onClick={() => mainHotkeyCapture.startCapture()} disabled={mainHotkeyCapture.saving} data-capturing={mainHotkeyCapture.capturing} style={{ cursor: mainHotkeyCapture.saving ? "wait" : "pointer", opacity: mainHotkeyCapture.saving ? 0.7 : 1 }}>
                        {mainHotkeyCapture.capturing ? t("settings.pressCombo") : hotkeyDisplay ? <Kbd combo={hotkeyDisplay} /> : null}
                      </button>
                      <button className="btn-ghost" onClick={handleResetHotkey} disabled={mainHotkeyCapture.saving} style={{ fontSize: 12, padding: "8px 10px", cursor: mainHotkeyCapture.saving ? "wait" : "pointer", opacity: mainHotkeyCapture.saving ? 0.7 : 1 }}>
                        {t("settings.resetF2")}
                      </button>
                    </div>
                    <p className="settings-hint">{t("settings.hotkeyHint")}</p>
                    <div className="settings-column" style={{ gap: 6, marginTop: 8 }}>
                      <span className="settings-option-desc">{t("settings.recordingMode")}</span>
                      <OptionPicker
                        binding={bindPicker(picker, "recordingMode")} shellClassName="" shellStyle={{ position: "relative", zIndex: picker.isOpen("recordingMode") ? 2 : 1 }}
                        ariaLabel={t("settings.recordingModeLabel")}
                        triggerContent={<span className="picker-trigger-copy"><strong>{t(selectedRecordingModeOption.labelKey)}</strong><span>{t(selectedRecordingModeOption.descKey)}</span></span>}
                      >
                        {recordingModeOptions.map((o) => (
                          <button key={`recording-mode-${o.key}`} type="button" className="picker-option" data-active={recordingMode === o.key}
                            onClick={() => { setRecordingModeState(o.key); picker.close(); writeLocalStorage(RECORDING_MODE_KEY, o.key); setRecordingMode(o.key === "toggle").catch(() => {}); }}>
                            <span className="picker-option-copy"><strong>{t(o.labelKey)}</strong><span>{t(o.descKey)}</span></span>
                          </button>
                        ))}
                      </OptionPicker>
                    </div>
                    {hotkeyDiagnostic?.systemConflict && <p className="settings-error" style={{ display: "flex", alignItems: "center", gap: 4 }}><AlertTriangle size={12} style={{ flexShrink: 0 }} /> {hotkeyDiagnostic.systemConflict}</p>}
                    {hotkeyDiagnostic?.warning && <p className="settings-hint">{hotkeyDiagnostic.warning}</p>}
                    {hotkeyStatusError && <p className="settings-error">{hotkeyStatusError}</p>}
                  </div>
                </section>

                <section className="settings-card" data-nav-id="microphone" style={{ position: "relative", zIndex: picker.isOpen("microphone") ? 8 : "auto" }}>
                  <div className="settings-section-header">
                    <Mic size={15} className="icon-accent" />
                    <h2 className="settings-section-title">{t("settings.microphone")}</h2>
                    <div className="settings-row" style={{ marginLeft: "auto", gap: 8, flex: "0 0 auto" }}>
                      <span className="settings-option-desc" style={{ whiteSpace: "nowrap" }}>{t("settings.levelMonitor")}</span>
                      <ToggleSwitch checked={mic.micLevelMonitorEnabled} label={t("settings.micLevelMonitor")} onClick={() => mic.handleMicLevelMonitorToggle(!mic.micLevelMonitorEnabled)} />
                    </div>
                  </div>
                  <div className="settings-column">
                    <div className="settings-row" style={{ alignItems: "center", gap: 10 }}>
                      <OptionPicker
                        binding={bindPicker(picker, "microphone")} shellClassName="" shellStyle={{ position: "relative", flex: 1, minWidth: 0 }}
                        triggerClassName="microphone-select" ariaLabel={t("settings.selectMic")} triggerDisabled={mic.deviceListLoading}
                        triggerStyle={{ opacity: mic.deviceListLoading ? 0.7 : 1, cursor: mic.deviceListLoading ? "wait" : "pointer" }}
                        triggerContent={<span className="picker-trigger-copy"><strong>{selectedInputDeviceOption.label}</strong><span>{selectedInputDeviceOption.desc}</span></span>}
                      >
                        <button type="button" className="picker-option" data-active={!mic.selectedInputDeviceName} onClick={() => { void mic.handleInputDeviceChange(""); }}>
                          <span className="picker-option-copy">
                            <strong>{t("settings.followSystemMic")}</strong>
                            <span>{mic.inputDevices.find((d) => d.isDefault)?.name ?? t("settings.autoUseDefault")}</span>
                          </span>
                        </button>
                        {mic.inputDevices.map((d) => (
                          <button key={d.name} type="button" className="picker-option" data-active={mic.selectedInputDeviceName === d.name} onClick={() => { void mic.handleInputDeviceChange(d.name); }}>
                            <span className="picker-option-copy">
                              <strong>{d.name}</strong>
                              <span>{d.isDefault ? t("settings.systemDefaultDevice") : t("settings.canSelect")}</span>
                            </span>
                          </button>
                        ))}
                      </OptionPicker>
                      <button className="btn-ghost btn-ghost-sm" disabled={mic.deviceListLoading} onClick={() => { void mic.refreshInputDevices(); }} style={{ opacity: mic.deviceListLoading ? 0.7 : 1 }}>{t("common.refresh")}</button>
                      <button className="test-btn" onClick={() => { void mic.handleTestMicrophone(); }}>{t("common.test")}</button>
                    </div>
                    <div className="mic-level-shell" aria-label={t("settings.micLevelPreview")}>
                      <div className="mic-level-fill" style={{ "--mic-level": `${Math.round(mic.micLevel * 100)}%` } as React.CSSProperties} />
                    </div>
                    <div className="settings-row" style={{ gap: 10 }}>
                      <span className="settings-hint">{!mic.micLevelMonitorEnabled ? t("settings.micMonitorOff") : isRecording ? t("settings.micRecordingPaused") : mic.micMonitorReady ? t("settings.micSpeakToTest") : t("settings.micNotStarted")}</span>
                      <span className="settings-option-desc">{Math.round(mic.micLevel * 100)}%</span>
                    </div>
                    {selectedDeviceMissing && <p className="settings-error">{t("settings.savedMicUnavailable")}</p>}
                  </div>
                </section>

                <section className="settings-card" data-nav-id="input">
                  <div className="settings-section-header"><ClipboardPaste size={15} className="icon-accent" /><h2 className="settings-section-title">{t("settings.inputMethod")}</h2></div>
                  <div className="input-method-list">
                    {inputOptions.map(({ key, icon: Icon, labelKey, descKey }) => (
                      <button key={key} className="input-method-item" aria-pressed={inputMethod === key}
                        onClick={() => { setInputMethod(key); writeLocalStorage(INPUT_METHOD_KEY, key); setInputMethodCommand(key).catch(() => {}); }}>
                        <Icon size={18} strokeWidth={1.5} style={{ color: inputMethod === key ? "var(--color-accent)" : "var(--color-text-tertiary)", flexShrink: 0 }} />
                        <div className="input-method-item-body">
                          <span className="settings-option-label">{t(labelKey)}</span>
                          <span className="settings-option-desc">{t(descKey)}</span>
                        </div>
                      </button>
                    ))}
                  </div>
                  <div className="settings-row" style={{ marginTop: 6 }}>
                    <div className="input-method-item-body">
                      <span className="permission-label">{t("settings.localNumberFormatting")}</span>
                      <span id="local-number-format-hint" className="settings-option-desc">{t("settings.localNumberFormattingHint")}</span>
                    </div>
                    <ToggleSwitch
                      checked={numberFormatting} label={t("settings.localNumberFormatting")} ariaDescribedBy="local-number-format-hint"
                      disabled={!settingsReady || numberFormatSaving}
                      onClick={async () => {
                        const next = !numberFormatting; setNumberFormatSaving(true);
                        try { await setLocalNumberFormatting(next); setProfile((c) => c && { ...c, local_number_formatting: next }); }
                        catch (err) { toast.error(err instanceof Error ? err.message : t("common.error")); }
                        finally { setNumberFormatSaving(false); }
                      }}
                    />
                  </div>
                  {numberFormatting && numberModel !== null && (
                    <div className="settings-row">
                      <span className="settings-option-desc">Q8_0 · 639 MB</span>
                      {numberModel === true ? <span role="status">{t("settings.localNumberModelReady")}</span> : (
                        <button type="button" className="theme-btn theme-btn-xs" disabled={numberModel === "downloading"} onClick={() => {
                          setNumberModel("downloading");
                          void localNumberModel(true).then(setNumberModel, () => { setNumberModel(false); toast.error(t("settings.downloadFailed")); });
                        }}>
                          {t(numberModel === "downloading" ? "common.loading" : "settings.localNumberModelDownload")}
                        </button>
                      )}
                    </div>
                  )}
                  <div className="settings-row" style={{ marginTop: 6 }}>
                    <span className="permission-label">{t("settings.recordingSound")}</span>
                    <ToggleSwitch checked={soundEnabled} label={t("settings.recordingSound")} onClick={() => { const next = !soundEnabled; setSoundEnabledState(next); writeLocalStorage(SOUND_ENABLED_KEY, String(next)); setSoundEnabled(next).catch(() => {}); }} />
                  </div>
                </section>

                <section className="settings-card" data-nav-id="ai-polish" style={{ position: "relative", zIndex: picker.isOpen("provider") || picker.isOpen("model") || picker.isOpen("polishReasoning") ? 8 : "auto" }}>
                  <div className="settings-section-header"><Sparkles size={15} className="icon-accent" /><h2 className="settings-section-title">{t("settings.aiPolish")}</h2></div>
                  <div className="settings-column" style={{ gap: 10 }}>
                    <ProcessingModeControl label={t("settings.aiPolish")} value={!aiPolishEnabled ? "off" : profile?.jev?.enabled ? "auto" : "on"} hint={t("settings.polishModeHint")} disabled={modeSaving || !profile} onChange={(mode) => { void handleProcessingMode("polish", mode); }} onConfigure={configureJev} />
                    <PolishStructureControl level={polishStructureLevel} onChange={handlePolishStructureLevelChange} />
                    <div className="settings-column" style={{ gap: 10 }}>
                      <div className="settings-column" style={{ gap: 6 }}>
                        <span className="settings-option-desc">{t("settings.provider")}</span>
                        <OptionPicker
                          binding={bindPicker(picker, "provider")} ariaLabel={t("settings.selectProvider")}
                          triggerContent={<span className="picker-trigger-copy"><strong>{currentLlmPreset.label}</strong><span>{customBaseUrl || currentLlmPreset.baseUrl}</span></span>}
                          search={{ value: providerSearch, onChange: setProviderSearch, placeholder: t("settings.searchProvider"), ariaLabel: t("settings.searchProviderLabel"), inputRef: providerSearchInputRef }}
                          popoverFooter={providerSupportsCustomEndpoint ? (
                            <button type="button" className="picker-popover-action is-danger" onClick={async () => {
                              const id = llmProvider; await handleProviderSelect("openai"); await removeCustomProvider(id); await refreshProfile(); await refreshAiPolishKey();
                            }}>
                              <Trash2 size={12} aria-hidden="true" />{t("settings.deleteProvider")}
                            </button>
                          ) : undefined}
                        >
                          {filteredProviderOptions.length > 0 ? filteredProviderOptions.map(({ key, label, desc, baseUrl, isCustom }) => (
                            <button key={key} type="button" className="picker-option" data-active={llmProvider === key} onClick={() => { void handleProviderSelect(key); }}>
                              <span className="picker-option-copy"><strong>{label}</strong><span>{desc}</span><code>{baseUrl}</code></span>
                              {isCustom && <span className="picker-option-badge">{t("settings.customProvider")}</span>}
                            </button>
                          )) : <div className="picker-empty">{t("settings.noMatchingProvider")}</div>}
                          {!addingProvider ? (
                            <button type="button" className="picker-option" style={{ borderTop: "1px solid var(--color-border)" }} onClick={(e) => { e.stopPropagation(); setAddingProvider(true); }}>
                              <span className="picker-option-copy"><strong><Plus size={12} style={{ verticalAlign: -1, marginRight: 4 }} />{t("settings.addCustomProvider")}</strong></span>
                            </button>
                          ) : (
                            <div style={{ padding: "8px 10px", display: "flex", flexDirection: "column", gap: 6, borderTop: "1px solid var(--color-border)" }}>
                              <input className="settings-input" placeholder={t("settings.providerName")} aria-label={t("settings.providerNameLabel")} value={newProviderName} onChange={(e) => setNewProviderName(e.target.value)} style={{ fontSize: 12 }} />
                              <input className="settings-input" placeholder="Base URL" aria-label={t("settings.providerBaseUrlLabel")} value={newProviderBaseUrl} onChange={(e) => setNewProviderBaseUrl(e.target.value)} style={{ fontSize: 12 }} />
                              <input className="settings-input" placeholder={t("settings.defaultModel")} aria-label={t("settings.defaultModelLabel")} value={newProviderModel} onChange={(e) => setNewProviderModel(e.target.value)} style={{ fontSize: 12 }} />
                              <select className="settings-input" aria-label={t("settings.apiFormatLabel")} value={newProviderFormat} onChange={(e) => setNewProviderFormat(e.target.value as ApiFormat)} style={{ fontSize: 12 }}>
                                <option value="openai_compat">{t("settings.openaiCompat")}</option><option value="anthropic">Anthropic</option>
                              </select>
                              <div style={{ display: "flex", gap: 6, justifyContent: "flex-end" }}>
                                <button className="btn-ghost btn-ghost-xs" onClick={() => { setAddingProvider(false); setNewProviderName(""); setNewProviderBaseUrl(""); setNewProviderModel(""); setNewProviderFormat("openai_compat"); }}>{t("common.cancel")}</button>
                                <button className="btn-ghost btn-ghost-xs" disabled={!newProviderName.trim() || !newProviderBaseUrl.trim()} onClick={() => {
                                  llmConfigSave.cancel();
                                  const [name, baseUrl, model] = [newProviderName.trim(), newProviderBaseUrl.trim(), newProviderModel.trim()];
                                  void addCustomProvider(name, baseUrl, model, newProviderFormat).then(async (id) => {
                                    setAddingProvider(false); setNewProviderName(""); setNewProviderBaseUrl(""); setNewProviderModel(""); setNewProviderFormat("openai_compat");
                                    await refreshProfile();
                                    const nextAssistantModel = resolveAssistantModelForPolishProviderChange({
                                      assistantUseSeparateModel, assistantProviderToPersist, savedAssistantModel: assistantModel,
                                      nextPolishModel: model, assistantDefaultModel: currentAssistantPreset.defaultModel,
                                    });
                                    polishProviderRef.current = id; setLlmProvider(id); setCustomBaseUrl(baseUrl); setCustomModel(model); setAssistantModel(nextAssistantModel);
                                    if (!assistantUseSeparateModel) setAssistantProviderState("");
                                    updateProviderDraft(id, baseUrl, model);
                                    scheduleLlmConfigSave({ provider: id, baseUrl, model, assistantModel: nextAssistantModel });
                                    await llmConfigSave.flush(); await refreshAiPolishKey(id);
                                  });
                                }}>{t("common.add")}</button>
                              </div>
                            </div>
                          )}
                        </OptionPicker>
                      </div>

                      <div className="settings-column" style={{ gap: 6 }}>
                        <span className="settings-option-desc">{t("settings.baseUrl")}</span>
                        <input type="text" className="settings-input" placeholder={t("settings.baseUrlPlaceholder")} aria-label={t("settings.baseUrlLabel")} value={customBaseUrl} readOnly={!providerSupportsCustomEndpoint}
                          onChange={(e) => { if (!providerSupportsCustomEndpoint) return; setCustomBaseUrl(e.target.value); updateProviderDraft(llmProvider, e.target.value, customModel); scheduleLlmConfigSave({ baseUrl: e.target.value }); }} />
                        <p className="settings-hint">{providerSupportsCustomEndpoint ? t("settings.baseUrlCustomHint") : t("settings.baseUrlFixedHint")}</p>
                      </div>

                      {llmProvider === "openai" && renderOpenaiAuthModeToggle()}
                      {shouldShowGrokBuildAuth(llmProvider) && renderXaiAuthModeToggle()}

                      <div className="settings-column" style={{ gap: 6 }}>
                        <span className="settings-option-desc">{t("settings.apiKey")}</span>
                        <SecretInput value={aiPolishApiKey} placeholder={`${currentLlmPreset.label} API Key`} ariaLabelShow={t("settings.showApiKey")} ariaLabelHide={t("settings.hideApiKey")}
                          onChange={(value) => {
                            const prov = polishProviderRef.current; const id = ++polishKeyEditIdRef.current; ++polishKeyRequestIdRef.current;
                            polishKeyDraftsRef.current[prov] = { value, id }; setAiPolishApiKey(value); aiPolishKeySave.schedule(value, prov, id);
                          }} />
                      </div>

                      {renderOpenaiCodexOauthBlock("polish")}
                      {shouldShowGrokBuildAuth(llmProvider) && renderGrokBuildOauthBlock("polish")}

                      <div className="settings-column" style={{ gap: 6 }}>
                        <div className="settings-row">
                          <span className="settings-option-desc">{t("settings.modelLabel")}</span>
                          <span className="settings-option-desc">{filteredAiModels.length}/{discovery.aiModels.length}</span>
                        </div>
                        <ModelComboPicker
                          binding={bindPicker(picker, "model")} value={customModel}
                          onChange={(nextModel) => {
                            const nextAssistantModel = resolveAssistantModelState({ assistantUseSeparateModel, savedAssistantModel: assistantModel, polishModel: nextModel, assistantDefaultModel: nextModel });
                            setCustomModel(nextModel); updateProviderDraft(llmProvider, customBaseUrl, nextModel);
                            scheduleLlmConfigSave({ model: nextModel, assistantModel: nextAssistantModel });
                            if (!assistantUseSeparateModel) setAssistantModel(nextModel);
                          }}
                          placeholder={t("settings.modelNamePlaceholder")} ariaLabel={t("settings.modelNameLabel")} openListLabel={t("settings.openModelList")}
                          hint={<p className="settings-hint" style={{ margin: 0 }}>{selectedAiModel?.ownedBy || (discovery.aiModels.length > 0 ? t("settings.availableModels", { count: discovery.aiModels.length }) : t("settings.canInputModelName"))}</p>}
                          search={aiModelSearch} onSearchChange={setAiModelSearch} searchPlaceholder={t("settings.searchModelPlaceholder")} searchAriaLabel={t("settings.searchModelLabel")} searchInputRef={modelSearchInputRef}
                          onSelect={handleModelSelect} onRefresh={() => { void discovery.refreshAiModelsNow(); }}
                          loading={discovery.aiModelsLoading} fetchingLabel={t("settings.fetching")} refreshLabel={t("common.refresh")}
                          sourceHint={discovery.aiModelsSourceUrl ? t("settings.modelSourceUrl", { url: discovery.aiModelsSourceUrl }) : t("settings.autoFetchHint")}
                          useAsModelLabel={t("settings.useAsModel", { name: aiModelSearch.trim() })} useAsModelDesc={t("settings.asCurrentModelName")}
                          models={filteredAiModels} defaultOwner={currentLlmPreset.label}
                          emptyText={discovery.aiModelsLoading ? t("settings.fetchModelsFromApi") : t(llmProvider === "xai" ? "settings.fillApiKeyOrGrokLogin" : "settings.fillApiKeyOrLogin")}
                        />
                      </div>
                      {discovery.aiModelsError && <p className="settings-error" role="status">{discovery.aiModelsError}</p>}
                      <ModelConnectionTest request={polishConnection} contextKey={modelTestAuthIdentity} disabled={!profile} />

                      <div className="settings-column" style={{ gap: 6 }}>
                        <span className="settings-option-desc">{t("settings.polishReasoningMode")}</span>
                        <OptionPicker
                          binding={bindPicker(picker, "polishReasoning")} shellClassName="" shellStyle={{ position: "relative" }}
                          ariaLabel={t("settings.polishReasoningLabel")} triggerDisabled={polishReasoningModeDisabled} triggerTitle={polishReasoningModeHint}
                          triggerStyle={{ opacity: polishReasoningModeDisabled ? 0.55 : 1, cursor: polishReasoningModeDisabled ? "not-allowed" : "pointer" }}
                          triggerContent={<span className="picker-trigger-copy"><strong>{t(selectedPolishReasoningOption.labelKey)}</strong><span>{t(selectedPolishReasoningOption.descKey)}</span></span>}
                        >
                          {reasoningModeOptions.map((o) => (
                            <button key={o.key} type="button" className="picker-option" data-active={polishReasoningMode === o.key}
                              onClick={() => { if (!polishReasoningModeDisabled) { setPolishReasoningMode(o.key); picker.close(); scheduleLlmConfigSave({ polishReasoningMode: o.key }); } }}>
                              <span className="picker-option-copy"><strong>{t(o.labelKey)}</strong><span>{t(o.descKey)}</span></span>
                            </button>
                          ))}
                        </OptionPicker>
                        <p className="settings-hint" style={{ margin: 0 }}>{polishReasoningModeHint}</p>
                      </div>
                    </div>

                    <SettingsDisclosure label={t("settings.customPrompt")}>
                      <div className="settings-column" style={{ gap: 6 }}>
                        <textarea className="settings-input" placeholder={t("settings.customPromptPlaceholder")} aria-label={t("settings.customPromptLabel")} value={customPromptState}
                          onChange={(e) => { setCustomPromptState(e.target.value); customPromptSave.schedule(e.target.value); }} rows={3} style={{ resize: "vertical", minHeight: 60, fontFamily: "inherit" }} />
                        <p className="settings-hint" style={{ margin: 0 }}>{t("settings.customPromptHint")}</p>
                      </div>
                    </SettingsDisclosure>
                    <p className="settings-hint">{t("settings.aiPolishLearnHint")}</p>
                  </div>
                </section>

                <section className="settings-card" data-nav-id="context" style={{ position: "relative", zIndex: picker.isOpen("webSearchProvider") ? 8 : "auto" }}>
                  <div className="settings-section-header"><Eye size={15} className="icon-accent" /><h2 className="settings-section-title">{t("settings.contextAndSearch")}</h2></div>
                  <div className="settings-column" style={{ gap: 16 }}>
                    <ProcessingModeControl label={t("settings.screenContext")} value={!screenContextEnabled ? "off" : profile?.jev?.screen_routing ? "auto" : "on"} hint={t("settings.screenModeHint")} disabled={modeSaving || !profile} onChange={(mode) => { void handleProcessingMode("screen", mode); }} onConfigure={configureJev} />
                    <SettingsReveal open={screenContextEnabled} gap={16}>
                      <div className="settings-column">
                        <div className="settings-row">
                          <div className="permission-item" style={{ gap: 8 }}>
                            <Eye size={14} className="icon-tertiary" />
                            <div className="settings-column" style={{ gap: 2 }}>
                              <span className="permission-label">{t("settings.screenVision")}</span>
                              <span className="settings-hint" style={{ margin: 0 }}>{t("settings.screenVisionHint")}</span>
                            </div>
                          </div>
                          <ToggleSwitch checked={screenVisionEnabled} label={t("settings.screenVision")} style={{ flexShrink: 0 }} onClick={() => handleScreenVisionToggle(!screenVisionEnabled)} />
                        </div>
                        <SettingsReveal open={screenVisionEnabled} gap={10}>
                          <ScreenVisionModelPicker
                            model={screenVisionModel} provider={screenVisionProvider} baseUrl={screenVisionBaseUrl} apiKey={screenVisionApiKey}
                            loggedIn={openaiPlanReady} authIdentity={modelTestAuthIdentity}
                            openaiAuthMode={screenVisionProvider === "openai" ? effectiveOpenaiAuthMode : undefined}
                            xaiAuthMode={screenVisionProvider === "xai" ? effectiveXaiAuthModeValue : undefined}
                            grokLoggedIn={grokBuildOauthStatus.loggedIn}
                            providerOptions={allProviderOptions.filter((o) => o.key !== "deepseek")}
                            onProviderChange={handleScreenVisionProviderChange}
                            onApiKeyChange={(value) => {
                              const id = ++screenVisionKeyEditIdRef.current; ++screenVisionKeyRequestIdRef.current;
                              screenVisionKeyDraftsRef.current[screenVisionProvider] = { value, id };
                              setScreenVisionApiKeyState(value); screenVisionKeySave.schedule(screenVisionProvider, value, id);
                            }}
                            onChange={setScreenVisionModel} onBlur={handleScreenVisionModelBlur}
                            onSelect={(m) => { if (m.trim()) saveVisionModel(m.trim()); }}
                          />
                        </SettingsReveal>
                      </div>
                    </SettingsReveal>

                    <ProcessingModeControl label={t("settings.webSearch")} value={!webSearchEnabled ? "off" : profile?.jev?.search_routing ? "auto" : "on"} hint={t("settings.searchModeHint")} disabled={modeSaving || !profile} onChange={(mode) => { void handleProcessingMode("search", mode); }} onConfigure={configureJev} />
                    <p className="settings-hint" style={{ margin: 0 }}>{assistantUsesOpenaiOauth ? t("settings.webSearchOauthHint") : t("settings.webSearchHint")}</p>
                    {assistantAuthSourceHint && <p className="settings-hint" style={{ margin: 0 }}>{t("settings.assistantAuthSourceLabel", { source: assistantAuthSourceHint })}</p>}
                    <SettingsReveal open={webSearchEnabled} gap={16}>
                      <div className="settings-column" style={{ gap: 10 }}>
                        <div className="settings-column" style={{ gap: 6 }}>
                          <span className="settings-option-desc">{t("settings.webSearchProvider")}</span>
                          <OptionPicker
                            binding={bindPicker(picker, "webSearchProvider")} shellClassName="" shellStyle={{ position: "relative" }}
                            ariaLabel={t("settings.webSearchProvider")}
                            triggerContent={<span className="picker-trigger-copy"><strong>{t(selectedWebSearchProviderOption.labelKey)}</strong><span>{t(selectedWebSearchProviderOption.descKey)}</span></span>}
                          >
                            {availableWebSearchProviderOptions.map((o) => (
                              <button key={o.key} type="button" className="picker-option" data-active={webSearchProvider === o.key} onClick={() => {
                                void webSearchKeySave.flush(); setWebSearchProviderState(o.key); setWebSearchApiKeyState("");
                                void refreshWebSearchKey(o.key); picker.close(); webSearchConfigSave.schedule(webSearchEnabled, o.key, webSearchMaxResults);
                              }}>
                                <span className="picker-option-copy"><strong>{t(o.labelKey)}</strong><span>{t(o.descKey)}</span></span>
                              </button>
                            ))}
                          </OptionPicker>
                        </div>
                        {selectedWebSearchProviderOption.key !== "model_native" && (
                          <div className="settings-column" style={{ gap: 6 }}>
                            <div className="settings-row">
                              <span className="settings-option-desc">{t("settings.webSearchMaxResults")}</span>
                              <span style={{ fontSize: 12, color: "var(--color-text-tertiary)", minWidth: 16, textAlign: "right" }}>{webSearchMaxResults}</span>
                            </div>
                            <input type="range" aria-label={t("settings.webSearchMaxResults")} min={1} max={10} step={1} value={webSearchMaxResults}
                              onChange={(e) => { const v = Number(e.target.value); setWebSearchMaxResultsState(v); webSearchConfigSave.schedule(webSearchEnabled, webSearchProvider, v); }} style={{ width: "100%" }} />
                          </div>
                        )}
                        {webSearchProviderNeedsKey(selectedWebSearchProviderOption.key) && (() => {
                          const [labelKey, placeholderKey] = webSearchKeyLabels[selectedWebSearchProviderOption.key];
                          return (
                            <div className="settings-column" style={{ gap: 6 }}>
                              <span className="settings-option-desc">{t(labelKey)}</span>
                              <SecretInput value={webSearchApiKey} placeholder={t(placeholderKey)} aria-label={t(labelKey)}
                                onChange={(val) => { webSearchKeyRequestIdRef.current += 1; setWebSearchApiKeyState(val); webSearchKeySave.schedule(selectedWebSearchProviderOption.key, val); }} />
                            </div>
                          );
                        })()}
                      </div>
                    </SettingsReveal>
                  </div>
                </section>

                <section className="settings-card" data-nav-id="jev">
                  <JevSettingsSection profile={profile} polishEnabled={aiPolishEnabled} onSaved={() => { void refreshProfile(); }} />
                </section>

                <section className="settings-card" data-nav-id="assistant" style={{ position: "relative", zIndex: picker.isOpen("assistantModel") || picker.isOpen("assistantReasoning") ? 8 : "auto" }}>
                  <div className="settings-section-header"><Sparkles size={15} className="icon-accent" /><h2 className="settings-section-title">{t("settings.assistant")}</h2></div>
                  <div className="settings-column" style={{ gap: 10 }}>
                    <div className="settings-row" style={{ alignItems: "center", gap: 10 }}>
                      <button className="theme-btn hotkey-capture-btn" onClick={() => assistantHotkeyCapture.startCapture()} disabled={assistantHotkeyCapture.saving} data-capturing={assistantHotkeyCapture.capturing}
                        style={{ cursor: assistantHotkeyCapture.saving ? "wait" : "pointer", opacity: assistantHotkeyCapture.saving ? 0.7 : 1 }}>
                        {assistantHotkeyCapture.capturing ? t("settings.pressAssistantHotkey") : assistantHotkeyDisplay ? <Kbd combo={assistantHotkeyDisplay} /> : t("settings.noAssistantHotkey")}
                      </button>
                      <button className="btn-ghost" onClick={() => handleClearHotkey(setAssistantHotkey, setAssistantHotkeyDisplay, t("settings.assistantHotkeyLabel"), assistantHotkeyCapture.cancelCapture)}
                        disabled={assistantHotkeyCapture.saving} style={{ fontSize: 12, padding: "8px 10px", cursor: assistantHotkeyCapture.saving ? "wait" : "pointer", opacity: assistantHotkeyCapture.saving ? 0.7 : 1 }}>
                        {t("common.clear")}
                      </button>
                    </div>
                    <p className="settings-hint" style={{ margin: 0 }}>{t("settings.assistantHint")}</p>
                    <div className="settings-row">
                      <div className="permission-item" style={{ gap: 8 }}>
                        <Sparkles size={14} className="icon-tertiary" />
                        <div className="settings-column" style={{ gap: 2 }}>
                          <span className="permission-label">{t("settings.useSeparateConfig")}</span>
                          <span className="settings-hint" style={{ margin: 0 }}>{t("settings.separateConfigHint")}</span>
                        </div>
                      </div>
                      <ToggleSwitch checked={assistantUseSeparateModel} label={t("settings.assistantSeparateConfig")} style={{ flexShrink: 0 }} onClick={() => handleAssistantModelToggle(!assistantUseSeparateModel)} />
                    </div>
                    {renderOpenaiCodexOauthBlock("assistant")}

                    <SettingsReveal open={assistantUseSeparateModel} gap={10}>
                      <div className="settings-column" style={{ gap: 6 }}>
                        <span className="settings-option-desc">{t("settings.assistantProvider")}</span>
                        <OptionPicker
                          binding={bindPicker(picker, "assistantProvider")} ariaLabel={t("settings.assistantProvider")}
                          triggerContent={<span className="picker-trigger-copy"><strong>{currentAssistantPreset.label}</strong><span>{currentAssistantPreset.baseUrl}</span></span>}
                          search={{ value: assistantProviderSearch, onChange: setAssistantProviderSearch, placeholder: t("settings.searchAssistantProvider"), ariaLabel: t("settings.searchAssistantProviderLabel"), autoFocus: true, toolbar: true }}
                        >
                          {filteredAssistantProviderOptions.map((opt) => (
                            <button key={`assistant-provider-${opt.key}`} type="button" className="picker-option" data-active={effectiveAssistantProvider === opt.key} onClick={() => handleAssistantProviderSelect(opt.key)}>
                              <span className="picker-option-copy"><strong>{opt.label}</strong><span>{opt.desc}</span></span>
                            </button>
                          ))}
                        </OptionPicker>

                        {assistantProviderDiffers ? (
                          <>
                            {effectiveAssistantProvider === "openai" && renderOpenaiAuthModeToggle()}
                            {shouldShowGrokBuildAuth(effectiveAssistantProvider) && renderXaiAuthModeToggle()}
                            <div className="settings-column" style={{ gap: 4 }}>
                              <span className="settings-option-desc">{currentAssistantPreset.label} API Key</span>
                              <SecretInput value={assistantApiKeyState} placeholder={`${currentAssistantPreset.label} API Key`} ariaLabel={t("settings.assistantApiKey")} ariaLabelShow={t("settings.showApiKey")} ariaLabelHide={t("settings.hideApiKey")}
                                onChange={(value) => {
                                  assistantKeyRequestIdRef.current += 1;
                                  const id = ++assistantKeyEditIdRef.current;
                                  assistantKeyDraftsRef.current[effectiveAssistantProvider] = { value, id };
                                  setAssistantKeySaves((prev) => ({ ...prev, [effectiveAssistantProvider]: { id, status: "saving" } }));
                                  setAssistantApiKeyState(value); assistantKeySave.schedule(value, effectiveAssistantProvider, id);
                                }} />
                              {assistantKeySaves[effectiveAssistantProvider]?.status !== "error" && assistantKeySaves[effectiveAssistantProvider] && (
                                <span role="status" className="settings-option-desc">{t(assistantKeySaves[effectiveAssistantProvider].status === "saving" ? "settings.savingApiKey" : "settings.apiKeySaved")}</span>
                              )}
                            </div>
                            {shouldShowGrokBuildAuth(effectiveAssistantProvider) && renderGrokBuildOauthBlock("assistant")}
                          </>
                        ) : null}
                        {Object.entries(assistantKeySaves).filter(([, save]) => save.status === "error").map(([provider]) => (
                          <div key={provider} className="settings-row" role="alert">
                            <span className="settings-option-desc">
                              {t("settings.assistantKeySaveFailed", { provider: customProviders.find((i) => i.id === provider)?.name ?? findLlmPreset(provider).label })}
                            </span>
                            <button type="button" className="btn-ghost-sm" onClick={() => {
                              const draft = assistantKeyDraftsRef.current[provider];
                              if (draft) { assistantKeySave.schedule(draft.value, provider, draft.id); void assistantKeySave.flush(); }
                            }}>{t("settings.retrySave")}</button>
                          </div>
                        ))}

                        <div className="settings-row">
                          <span className="settings-option-desc">{t("settings.assistantModel")}</span>
                          <span className="settings-option-desc">{filteredAssistantModels.length}/{effectiveAssistantModels.length}</span>
                        </div>
                        <ModelComboPicker
                          binding={bindPicker(picker, "assistantModel")} keyPrefix="assistant-model-" value={assistantModel}
                          onChange={(nextModel) => { setAssistantModel(nextModel); scheduleLlmConfigSave({ assistantUseSeparateModel: true, assistantModel: nextModel }); }}
                          placeholder={t("settings.assistantModelPlaceholder")} ariaLabel={t("settings.assistantModelLabel")} openListLabel={t("settings.openAssistantModelList")}
                          hint={<p className="settings-hint" style={{ margin: 0 }}>{selectedAssistantAiModel?.ownedBy || (effectiveAssistantModels.length > 0 ? t("settings.availableModels", { count: effectiveAssistantModels.length }) : t("settings.canInputModelName"))}</p>}
                          search={assistantModelSearch} onSearchChange={setAssistantModelSearch} searchPlaceholder={t("settings.searchModelPlaceholder")} searchAriaLabel={t("settings.searchAssistantModel")} searchInputRef={assistantModelSearchInputRef}
                          onSelect={handleAssistantModelSelect} onRefresh={() => { void (assistantProviderDiffers ? discovery.refreshAssistantModelsNow() : discovery.refreshAiModelsNow()); }}
                          loading={assistantProviderDiffers ? discovery.assistantModelsLoading : discovery.aiModelsLoading}
                          fetchingLabel={t("settings.fetching")} refreshLabel={t("common.refresh")}
                          useAsModelLabel={t("settings.useAsModel", { name: assistantModelSearch.trim() })} useAsModelDesc={t("settings.asAssistantModelName")}
                          models={filteredAssistantModels} defaultOwner={currentAssistantPreset.label}
                          emptyText={(assistantProviderDiffers ? discovery.assistantModelsLoading : discovery.aiModelsLoading) ? t("settings.fetchModelsFromApi")
                            : (assistantProviderDiffers && !assistantHasAuth) ? t(effectiveAssistantProvider === "xai" ? "settings.fillApiKeyOrGrokLogin" : "settings.fillAssistantApiKeyOrLogin")
                            : t((assistantProviderDiffers ? effectiveAssistantProvider : llmProvider) === "xai" ? "settings.fillApiKeyOrGrokLogin" : "settings.fillApiKeyOrLogin")}
                        />
                      </div>
                      {(assistantProviderDiffers ? discovery.assistantModelsError : discovery.aiModelsError) && (
                        <p className="settings-error" role="status">{assistantProviderDiffers ? discovery.assistantModelsError : discovery.aiModelsError}</p>
                      )}
                    </SettingsReveal>
                    <SettingsReveal open={!assistantUseSeparateModel} gap={10}>
                      <p className="settings-hint" style={{ margin: 0 }}>{t("settings.sharedProviderAndModel", { provider: currentLlmPreset.label, model: customModel || currentLlmPreset.defaultModel })}</p>
                    </SettingsReveal>
                    <ModelConnectionTest disabled={!profile} contextKey={modelTestAuthIdentity}
                      request={{
                        target: "assistant", provider: effectiveAssistantProvider, baseUrl: assistantReasoningProbeTarget.baseUrl,
                        model: assistantReasoningProbeTarget.model, apiKey: assistantUseSeparateModel ? assistantManualApiKey : polishManualApiKey,
                        reasoningMode: assistantReasoningMode, openaiAuthMode: effectiveOpenaiAuthMode, xaiAuthMode: effectiveXaiAuthModeValue,
                      }} />

                    <div className="settings-column" style={{ gap: 6 }}>
                      <span className="settings-option-desc">{t("settings.assistantReasoningMode")}</span>
                      <OptionPicker
                        binding={bindPicker(picker, "assistantReasoning")} shellClassName="" shellStyle={{ position: "relative" }}
                        ariaLabel={t("settings.assistantReasoningLabel")} triggerDisabled={assistantReasoningModeDisabled} triggerTitle={assistantReasoningModeHint}
                        triggerStyle={{ opacity: assistantReasoningModeDisabled ? 0.55 : 1, cursor: assistantReasoningModeDisabled ? "not-allowed" : "pointer" }}
                        triggerContent={<span className="picker-trigger-copy"><strong>{t(selectedAssistantReasoningOption.labelKey)}</strong><span>{t(selectedAssistantReasoningOption.descKey)}</span></span>}
                      >
                        {reasoningModeOptions.map((o) => (
                          <button key={`assistant-${o.key}`} type="button" className="picker-option" data-active={assistantReasoningMode === o.key}
                            onClick={() => { if (!assistantReasoningModeDisabled) { setAssistantReasoningMode(o.key); picker.close(); scheduleLlmConfigSave({ assistantReasoningMode: o.key }); } }}>
                            <span className="picker-option-copy"><strong>{t(o.labelKey)}</strong><span>{t(o.descKey)}</span></span>
                          </button>
                        ))}
                      </OptionPicker>
                      <p className="settings-hint" style={{ margin: 0 }}>{assistantReasoningModeHint}</p>
                    </div>

                    <SettingsDisclosure label={t("settings.customAssistantPrompt")}>
                      <div className="settings-column" style={{ gap: 6 }}>
                        <textarea className="settings-input" placeholder={t("settings.assistantPromptPlaceholder")} aria-label={t("settings.assistantPromptLabel")} value={assistantPromptState}
                          onChange={(e) => { setAssistantPromptState(e.target.value); assistantPromptSave.schedule(e.target.value); }} rows={4} style={{ resize: "vertical", minHeight: 84, fontFamily: "inherit" }} />
                        <p className="settings-hint" style={{ margin: 0 }}>{t("settings.assistantPromptHint")}</p>
                      </div>
                    </SettingsDisclosure>
                  </div>
                </section>

                <SelectionAssistantSettingsSection
                  profile={profile} polishConnection={polishConnection} authIdentity={modelTestAuthIdentity}
                  onConfigureJev={configureJev} onSaved={() => { void refreshProfile(); }}
                  openaiAuthMode={effectiveOpenaiAuthMode} openaiOauthLoggedIn={openaiPlanReady}
                  xaiAuthMode={effectiveXaiAuthModeValue} grokOauthLoggedIn={grokBuildOauthStatus.loggedIn}
                  openaiControls={<>{renderOpenaiAuthModeToggle()}{renderOpenaiCodexOauthBlock("assistant", true, "selectionChatgptAccount")}</>}
                  grokAuthToggle={renderXaiAuthModeToggle()} grokOauthBlock={renderGrokBuildOauthBlock("assistant", true)}
                />

                <TranslationSettingsSection
                  target={translationTarget} hotkeyDisplay={translationHotkeyDisplay} hotkeyCapture={translationHotkeyCapture}
                  onClearHotkey={() => handleClearHotkey(setTranslationHotkey, setTranslationHotkeyDisplay, t("settings.translationHotkeyLabel"), translationHotkeyCapture.cancelCapture)}
                  onSelectTarget={handleTranslationSelect}
                />
                <AppProfileRulesSettingsSection profile={profile} onSaved={() => { void refreshProfile(); }} />
                <HistorySettingsSection profile={profile} onSaved={() => { void refreshProfile(); }} />

                <section className="settings-card" data-nav-id="vocabulary">
                  <div className="settings-section-header">
                    <BookOpen size={15} className="icon-accent" />
                    <h2 className="settings-section-title">{t("settings.vocabulary")}</h2>
                    {profile && <span style={{ marginLeft: "auto", fontSize: 11, color: "var(--color-text-tertiary)" }}>{t("settings.hotWordsCount", { count: profile.hot_words.length, transcriptions: profile.total_transcriptions })}</span>}
                  </div>
                  <div className="settings-column" style={{ gap: 8 }}>
                    <div style={{ display: "flex", gap: 6 }}>
                      <input type="text" placeholder={t("settings.addHotWordPlaceholder")} aria-label={t("settings.addHotWordLabel")} value={newHotWord}
                        onChange={(e) => setNewHotWord(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && newHotWord.trim()) handleAddHotWord(); }}
                        style={{ flex: 1, padding: "7px 10px", borderRadius: 8, border: "1px solid var(--color-border)", background: "var(--color-bg-secondary)", color: "var(--color-text-primary)", fontSize: 13, outline: "none" }} />
                      <button type="button" className="test-btn" aria-label={t("settings.addHotWordLabel")} onClick={handleAddHotWord} style={{ padding: "7px 12px" }}><Plus size={14} /></button>
                    </div>
                    {profile && profile.hot_words.length > 0 && (
                      <div style={{ display: "flex", flexWrap: "wrap", gap: 4, maxHeight: 120, overflow: "auto", padding: "4px 0" }}>
                        {[...profile.hot_words].sort((a, b) => b.weight - a.weight || b.use_count - a.use_count).map((hw) => (
                          <span key={hw.text} style={{ display: "inline-flex", alignItems: "center", gap: 4, padding: "3px 8px", borderRadius: 12, background: "var(--color-bg-secondary)", border: `1px solid ${sourceColors[hw.source] ?? "var(--color-border)"}`, fontSize: 12, color: "var(--color-text-secondary)" }}>
                            <span style={{ width: 6, height: 6, borderRadius: "50%", background: sourceColors[hw.source] ?? "var(--color-border)", flexShrink: 0 }} />
                            {hw.text}
                            <button type="button" className="hot-word-remove" aria-label={t("settings.removeHotWordLabel", { word: hw.text })}
                              onClick={() => { removeHotWord(hw.text).then(() => refreshProfile()).catch(() => toast.error(t("settings.hotWordRemoveFailed"))); }}>
                              <X size={10} />
                            </button>
                          </span>
                        ))}
                      </div>
                    )}
                    <div style={{ marginTop: 12, paddingTop: 12, borderTop: "1px solid var(--color-border-subtle)" }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        <label style={{ fontSize: 13, color: "var(--color-text-primary)", flex: 1 }}>{t("settings.correctionRules")}</label>
                        <span style={{ fontSize: 11, color: "var(--color-text-tertiary)" }}>{profile ? t("settings.correctionRulesCount", { count: profile.correction_patterns.length }) : ""}</span>
                        <button ref={correctionManageButtonRef} className="btn-ghost" onClick={() => setCorrectionModalOpen(true)} style={{ padding: "4px 10px", fontSize: 12 }}>{t("settings.correctionManage")}</button>
                      </div>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                      {Object.entries(sourceLabels).map(([key, label]) => (
                        <span key={key} style={{ display: "flex", alignItems: "center", gap: 3, fontSize: 11, color: "var(--color-text-tertiary)" }}>
                          <span style={{ width: 6, height: 6, borderRadius: "50%", background: sourceColors[key] }} />{t(label)}
                        </span>
                      ))}
                      <span style={{ flex: 1 }} />
                    </div>
                  </div>
                </section>

                <SystemSettingsSections
                  lastExportPath={sys.lastExportPath} exporting={sys.exporting} autostart={sys.autostart} autostartLoading={sys.autostartLoading}
                  autostartMinimized={sys.autostartMinimized} autostartMinimizedLoading={sys.autostartMinimizedLoading}
                  appVersion={sys.appVersion} updateStatusText={sys.updateStatusText} latestAvailableVersion={sys.latestAvailableVersion} updateChecking={sys.updateChecking}
                  onExport={() => { void sys.handleExportConfig(); }} onCopyExportPath={() => { void sys.handleCopyExportPath(); }}
                  onImport={sys.handleImportConfig} onTestPaste={() => { void sys.handleTestPaste(); }}
                  onToggleAutostart={() => { void sys.handleAutostartToggle(); }} onToggleAutostartMinimized={() => { void sys.handleAutostartMinimizedToggle(); }}
                  onUpdateAction={() => { void (sys.latestAvailableVersion ? sys.handleOpenReleasePage() : sys.handleCheckForUpdates()); }}
                />
              </div>
            </div>

            <div className="settings-footer" style={{ padding: `10px ${PADDING}px` }}>
              <p className="settings-footer-text">
                {t("settings.footer")} <span className="settings-footer-version">v{sys.appVersion}</span>
                <span style={{ margin: "0 6px" }}>·</span>{t("settings.footerSubtitle")}
              </p>
            </div>
          </>
        )}
      </div>

      {profile && !profileLoadError && correctionModalOpen && (
        <Suspense fallback={null}>
          <CorrectionRulesModal
            profile={profile} polishConnection={polishConnection} authIdentity={modelTestAuthIdentity} allProviderOptions={allProviderOptions}
            validationEnabled={validationEnabled} setValidationEnabled={setValidationEnabled}
            validationUseSeparateModel={validationUseSeparateModel} setValidationUseSeparateModel={setValidationUseSeparateModel}
            validationProvider={validationProvider} setValidationProvider={setValidationProvider}
            validationModel={validationModel} setValidationModel={setValidationModel}
            validationRunning={validationRunning} setValidationRunning={setValidationRunning}
            validationResult={validationResult} setValidationResult={setValidationResult}
            returnFocusRef={correctionManageButtonRef} onClose={() => setCorrectionModalOpen(false)} onRefreshProfile={() => { void refreshProfile(); }}
          />
        </Suspense>
      )}
    </div>
  );
}
