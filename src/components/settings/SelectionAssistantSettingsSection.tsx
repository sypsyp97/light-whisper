import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ChevronsUpDown, MousePointer2 } from "lucide-react";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";

import SecretInput from "@/components/SecretInput";
import ModelConnectionTest from "./ModelConnectionTest";
import TranslationLanguagePicker from "@/components/settings/TranslationLanguagePicker";
import ProcessingModeControl from "@/components/settings/ProcessingModeControl";
import { SettingsDisclosure, SettingsReveal } from "@/components/settings/SettingsReveal";
import { resolveSelectionModelConfig } from "@/features/selection-assistant/modelConfig";
import { useDebouncedCallback } from "@/hooks/useDebouncedCallback";
import { useExclusivePicker } from "@/hooks/useExclusivePicker";
import { findLlmPreset, resolveModelId, llmProviderOptions, reasoningModeOptions } from "@/lib/llmModelOptions";
import { getSelectionApiKey, listAiModels, setSelectionApiKey, setSelectionAssistantConfig, type ModelConnectionRequest } from "@/api/tauri";
import { shouldShowGrokBuildAuth } from "@/lib/grokBuildAuth";
import { hasLlmAuth } from "@/lib/llmAuth";
import type { AiModelInfo, LlmReasoningMode, OpenaiAuthMode, UserProfile, XaiAuthMode } from "@/types";
import { bindPicker, filterModels, filterProviders, OptionPicker, ToggleSwitch } from "./SettingsControls";

interface SelectionAssistantSettingsSectionProps {
  profile: UserProfile | null;
  polishConnection?: ModelConnectionRequest;
  authIdentity?: string;
  openaiAuthMode: OpenaiAuthMode;
  openaiOauthLoggedIn: boolean;
  xaiAuthMode?: XaiAuthMode;
  grokOauthLoggedIn?: boolean;
  openaiControls: ReactNode;
  grokAuthToggle?: ReactNode;
  grokOauthBlock?: ReactNode;
  onConfigureJev: () => void;
  onSaved: () => void;
}

export default function SelectionAssistantSettingsSection({
  profile, polishConnection, authIdentity, openaiAuthMode, openaiOauthLoggedIn, xaiAuthMode = "api_key",
  grokOauthLoggedIn = false, openaiControls, grokAuthToggle = null, grokOauthBlock = null, onConfigureJev, onSaved,
}: SelectionAssistantSettingsSectionProps) {
  const { t } = useTranslation();
  const picker = useExclusivePicker<"selectionProvider" | "selectionModel" | "selectionReasoning" | "selectionLanguage">();
  const [enabled, setEnabled] = useState(false);
  const [autoScreenshot, setAutoScreenshot] = useState(false);
  const [screenshotRouting, setScreenshotRouting] = useState(false);
  const [customPrompt, setCustomPrompt] = useState("");
  const [translationTarget, setTranslationTarget] = useState("English");
  const [excludedApps, setExcludedApps] = useState("");
  const [separate, setSeparate] = useState(false);
  const [provider, setProvider] = useState("openai");
  const [model, setModel] = useState(findLlmPreset("openai").defaultModel);
  const [reasoning, setReasoning] = useState<LlmReasoningMode>("provider_default");
  const [apiKey, setApiKey] = useState("");
  const [apiKeyOwner, setApiKeyOwner] = useState<string | null>(null);
  const [keyReadFailed, setKeyReadFailed] = useState(false);
  const keyReadVersion = useRef(0);
  const [providerSearch, setProviderSearch] = useState("");
  const [modelSearch, setModelSearch] = useState("");
  const [availableModels, setAvailableModels] = useState<AiModelInfo[]>([]);
  const [modelsLoading, setModelsLoading] = useState(false);
  const [modelsError, setModelsError] = useState("");
  const [modelRefreshToken, setModelRefreshToken] = useState(0);
  const selectionConfigDirty = useRef(false);
  const selectionConfigRevision = useRef(0);
  const lastHydratedSelectionConfig = useRef<string | null>(null);
  const latestSelectionConfig = useRef<Parameters<typeof setSelectionAssistantConfig>[0] | null>(null);
  latestSelectionConfig.current = {
    enabled, autoScreenshot, screenshotRouting, customPrompt: customPrompt.trim() || null, translationTarget,
    excludedApps: excludedApps.split(/[,;\n]/).map((v) => v.trim()).filter(Boolean),
    useSeparateModel: separate, provider: separate ? provider : null, model: separate ? model : null, reasoningMode: reasoning,
  };
  const selectionKeySave = useDebouncedCallback((keyProvider: string, value: string) => {
    setSelectionApiKey(keyProvider, value).catch(() => { toast.error(t("settings.selectionSaveFailed")); });
  }, 400, { onUnmount: "flush" });
  const selectionConfigSave = useDebouncedCallback(() => {
    const config = latestSelectionConfig.current;
    if (config === null) return;
    const revision = selectionConfigRevision.current;
    return setSelectionAssistantConfig(config).then(() => {
      if (selectionConfigRevision.current === revision) { selectionConfigDirty.current = false; onSaved(); }
    }).catch(() => { toast.error(t("settings.selectionSaveFailed")); });
  }, 350, { onUnmount: "flush" });
  const scheduleSave = () => { selectionConfigDirty.current = true; selectionConfigRevision.current += 1; selectionConfigSave.schedule(); };

  const profileSelectionConfig = useMemo(() => {
    if (!profile) return null;
    const config = profile.selection_assistant ?? {
      enabled: false, auto_screenshot: false, screenshot_routing: false, custom_prompt: null,
      translation_target: "English", excluded_apps: ["light-whisper.exe", "snipaste.exe", "pixpin.exe", "sharex.exe"],
    };
    const resolved = resolveSelectionModelConfig(profile.llm_provider);
    const customProvider = profile.llm_provider.custom_providers?.find((item) => item.id === resolved.provider);
    const value: Parameters<typeof setSelectionAssistantConfig>[0] = {
      enabled: config.enabled, autoScreenshot: Boolean(config.auto_screenshot), screenshotRouting: Boolean(config.screenshot_routing),
      customPrompt: config.custom_prompt ?? null, translationTarget: config.translation_target, excludedApps: config.excluded_apps,
      useSeparateModel: !resolved.followsPolish, provider: resolved.provider,
      model: resolved.model || customProvider?.model || findLlmPreset(resolved.provider).defaultModel || "",
      reasoningMode: resolved.reasoningMode,
    };
    return { signature: JSON.stringify(value), value };
  }, [profile]);

  const providers = useMemo(() => [
    ...llmProviderOptions.map((item) => ({ ...item, desc: t(item.descKey), isCustom: false as const })),
    ...(profile?.llm_provider.custom_providers ?? []).map((item) => ({
      key: item.id, label: item.name, desc: item.api_format === "anthropic" ? "Anthropic" : t("settings.openaiCompat"),
      baseUrl: item.base_url, defaultModel: item.model, models: [item.model] as readonly string[], isCustom: true as const,
    })),
  ], [profile?.llm_provider.custom_providers, t]);
  const currentProvider = providers.find((item) => item.key === provider) ?? { ...findLlmPreset(provider), desc: "", isCustom: false as const };
  const filteredProviders = filterProviders(providers, providerSearch);
  const effectiveModels: AiModelInfo[] = availableModels.length > 0 ? availableModels : currentProvider.models.map((id) => ({ id }));
  const filteredModels = filterModels(effectiveModels, modelSearch);
  const selectedReasoning = reasoningModeOptions.find((item) => item.key === reasoning) ?? reasoningModeOptions[0];

  useEffect(() => {
    if (!profileSelectionConfig || profileSelectionConfig.signature === lastHydratedSelectionConfig.current || selectionConfigDirty.current) return;
    const c = profileSelectionConfig.value;
    setEnabled(c.enabled); setAutoScreenshot(c.autoScreenshot); setScreenshotRouting(c.screenshotRouting);
    setCustomPrompt(c.customPrompt ?? ""); setTranslationTarget(c.translationTarget); setExcludedApps(c.excludedApps.join("\n"));
    setSeparate(c.useSeparateModel); setProvider(c.provider ?? "openai"); setModel(c.model ?? ""); setReasoning(c.reasoningMode);
    lastHydratedSelectionConfig.current = profileSelectionConfig.signature;
  }, [profileSelectionConfig]);

  useEffect(() => {
    const version = ++keyReadVersion.current;
    setApiKey(""); setApiKeyOwner(null); setKeyReadFailed(false);
    if (!profile || !separate) return;
    let disposed = false;
    void getSelectionApiKey(provider).then((value) => {
      if (!disposed && keyReadVersion.current === version) { setApiKey(value); setApiKeyOwner(provider); }
    }).catch(() => { if (!disposed && keyReadVersion.current === version) setKeyReadFailed(true); });
    return () => { disposed = true; };
  }, [Boolean(profile), provider, separate]);

  useEffect(() => {
    setModelsLoading(false);
    if (!separate) { setAvailableModels([]); setModelsError(""); return; }
    setAvailableModels(currentProvider.models.map((id) => ({ id })));
    if (!hasLlmAuth({ provider, apiKey, openaiAuthMode, openaiOauthReady: openaiOauthLoggedIn, xaiAuthMode, grokOauthReady: grokOauthLoggedIn })) return;
    let disposed = false;
    const timer = window.setTimeout(() => {
      setModelsLoading(true); setModelsError("");
      void listAiModels(provider, currentProvider.isCustom ? currentProvider.baseUrl : undefined, apiKey, modelRefreshToken > 0,
        provider === "openai" ? openaiAuthMode : undefined, provider === "xai" ? xaiAuthMode : undefined)
        .then((payload) => { if (!disposed) setAvailableModels(payload.models); })
        .catch((err) => { if (!disposed) setModelsError(err instanceof Error ? err.message : String(err)); })
        .finally(() => { if (!disposed) setModelsLoading(false); });
    }, 350);
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [apiKey, currentProvider.baseUrl, currentProvider.isCustom, currentProvider.models, grokOauthLoggedIn, modelRefreshToken, openaiAuthMode, openaiOauthLoggedIn, provider, separate, xaiAuthMode]);

  return (
    <section className="settings-card" data-nav-id="selection-assistant">
      <div className="settings-section-header">
        <MousePointer2 size={15} className="icon-accent" />
        <h2 className="settings-section-title">{t("settings.selectionAssistant")}</h2>
      </div>
      <div className="settings-column" style={{ gap: 12 }}>
        <p className="settings-hint" style={{ margin: 0 }}>{t("settings.selectionAssistantHint")}</p>
        <div className="settings-row">
          <div className="settings-column" style={{ gap: 2 }}>
            <span className="permission-label">{t("settings.selectionAssistantEnabled")}</span>
            <span className="settings-hint" style={{ margin: 0 }}>{t("settings.selectionAssistantEnabledHint")}</span>
          </div>
          <ToggleSwitch checked={enabled} label={t("settings.selectionAssistantEnabled")} style={{ flexShrink: 0 }} onClick={() => { setEnabled((v) => !v); scheduleSave(); }} />
        </div>
        <ProcessingModeControl
          label={t("settings.selectionAutoScreenshot")}
          value={!autoScreenshot ? "off" : screenshotRouting ? "auto" : "on"}
          hint={t("settings.selectionAutoScreenshotHint")}
          onChange={(mode) => { setAutoScreenshot(mode !== "off"); setScreenshotRouting(mode === "auto"); scheduleSave(); }}
          onConfigure={onConfigureJev}
        />
        <div className="settings-row">
          <div className="settings-column" style={{ gap: 2 }}>
            <span className="permission-label">{t("settings.selectionSeparateConfig")}</span>
            <span className="settings-hint" style={{ margin: 0 }}>{t("settings.selectionSeparateConfigHint")}</span>
          </div>
          <ToggleSwitch checked={separate} label={t("settings.selectionSeparateConfig")} style={{ flexShrink: 0 }} onClick={() => { setSeparate((v) => !v); scheduleSave(); }} />
        </div>

        <SettingsReveal open={separate} gap={12}>
          <div className="settings-column" style={{ gap: 8 }}>
            <span className="settings-option-desc">{t("settings.selectionProvider")}</span>
            <div className="picker-shell" ref={picker.setRef("selectionProvider")}>
              <button type="button" className="picker-trigger" data-open={picker.isOpen("selectionProvider")} aria-haspopup="listbox" aria-expanded={picker.isExpanded("selectionProvider")} aria-label={t("settings.selectionProvider")} onClick={() => picker.toggle("selectionProvider")}>
                <span className="picker-trigger-copy"><strong>{currentProvider.label}</strong><span>{currentProvider.baseUrl}</span></span>
                <ChevronsUpDown size={14} className="icon-tertiary" />
              </button>
              {picker.isOpen("selectionProvider") && (
                <div className={picker.popoverClass("selectionProvider")}>
                  <div className="picker-toolbar">
                    <input type="text" className="settings-input picker-search-input" placeholder={t("settings.searchAssistantProvider")} aria-label={t("settings.searchAssistantProviderLabel")} value={providerSearch} onChange={(e) => setProviderSearch(e.target.value)} autoFocus />
                  </div>
                  <div className="picker-list" role="listbox">
                    {filteredProviders.map((item) => (
                      <button key={item.key} type="button" className="picker-option" data-active={provider === item.key} onClick={() => {
                        void selectionKeySave.flush(); keyReadVersion.current += 1;
                        setApiKey(""); setApiKeyOwner(null); setProvider(item.key); setModel(item.defaultModel);
                        setProviderSearch(""); setModelSearch(""); setModelRefreshToken(0); picker.close(); scheduleSave();
                      }}>
                        <span className="picker-option-copy"><strong>{item.label}</strong><span>{item.desc}</span></span>
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </div>

            {provider === "openai" ? openaiControls : null}
            {shouldShowGrokBuildAuth(provider) ? grokAuthToggle : null}
            <div className="settings-column" style={{ gap: 4 }}>
              <span className="settings-option-desc">{currentProvider.label} API Key</span>
              <SecretInput value={apiKey} placeholder={`${currentProvider.label} API Key`} ariaLabel={t("settings.selectionApiKey")} ariaLabelShow={t("settings.showApiKey")} ariaLabelHide={t("settings.hideApiKey")}
                onChange={(value) => { keyReadVersion.current += 1; setApiKeyOwner(provider); setKeyReadFailed(false); setApiKey(value); selectionKeySave.schedule(provider, value); }} />
            </div>
            {shouldShowGrokBuildAuth(provider) ? grokOauthBlock : null}

            <div className="settings-row">
              <span className="settings-option-desc">{t("settings.selectionModel")}</span>
              <span className="settings-option-desc">{filteredModels.length}/{effectiveModels.length}</span>
            </div>
            <div className="picker-shell" ref={picker.setRef("selectionModel")}>
              <div className="picker-inline-row">
                <input className="settings-input" value={model} placeholder={t("settings.assistantModelPlaceholder")} aria-label={t("settings.assistantModelLabel")} onChange={(e) => { setModel(e.target.value); scheduleSave(); }} />
                <button type="button" className="picker-inline-button" data-open={picker.isOpen("selectionModel")} aria-haspopup="listbox" aria-expanded={picker.isExpanded("selectionModel")} aria-label={t("settings.openAssistantModelList")} title={t("settings.openAssistantModelList")} onClick={() => picker.toggle("selectionModel")}>
                  <ChevronsUpDown size={14} className="icon-tertiary" />
                </button>
              </div>
              {picker.isOpen("selectionModel") && (
                <div className={picker.popoverClass("selectionModel")}>
                  <div className="picker-toolbar">
                    <input type="text" className="settings-input picker-search-input" placeholder={t("settings.searchModelPlaceholder")} aria-label={t("settings.searchAssistantModel")} value={modelSearch} onChange={(e) => setModelSearch(e.target.value)} />
                    <button type="button" className="btn-ghost btn-ghost-sm" disabled={modelsLoading} onClick={() => setModelRefreshToken((v) => v + 1)}>{modelsLoading ? t("settings.fetching") : t("common.refresh")}</button>
                  </div>
                  {modelSearch.trim() ? (
                    <button type="button" className="picker-option picker-option-action" onClick={() => { setModel(resolveModelId(modelSearch, effectiveModels)); setModelSearch(""); picker.close(); scheduleSave(); }}>
                      <span className="picker-option-copy"><strong>{t("settings.useAsModel", { name: modelSearch.trim() })}</strong><span>{t("settings.asAssistantModelName")}</span></span>
                    </button>
                  ) : null}
                  <div className="picker-list" role="listbox">
                    {filteredModels.length > 0 ? filteredModels.map((item) => (
                      <button key={item.id} type="button" className="picker-option" data-active={model === item.id} onClick={() => { setModel(item.id); setModelSearch(""); picker.close(); scheduleSave(); }}>
                        <span className="picker-option-copy"><strong>{item.displayName || item.id}</strong><span>{item.ownedBy || currentProvider.label}</span></span>
                      </button>
                    )) : (
                      <div className="picker-empty">{modelsLoading ? t("settings.fetchModelsFromApi") : modelsError || t(provider === "xai" ? "settings.fillApiKeyOrGrokLogin" : "settings.fillApiKeyOrLogin")}</div>
                    )}
                  </div>
                </div>
              )}
            </div>

            <span className="settings-option-desc">{t("settings.selectionReasoning")}</span>
            <OptionPicker
              binding={bindPicker(picker, "selectionReasoning")}
              ariaLabel={t("settings.assistantReasoningLabel")}
              triggerContent={<span className="picker-trigger-copy"><strong>{t(selectedReasoning.labelKey)}</strong><span>{t(selectedReasoning.descKey)}</span></span>}
            >
              {reasoningModeOptions.map((item) => (
                <button key={item.key} type="button" className="picker-option" data-active={reasoning === item.key} onClick={() => { setReasoning(item.key); picker.close(); scheduleSave(); }}>
                  <span className="picker-option-copy"><strong>{t(item.labelKey)}</strong><span>{t(item.descKey)}</span></span>
                </button>
              ))}
            </OptionPicker>
          </div>
        </SettingsReveal>

        {separate && keyReadFailed && <p className="settings-error" role="alert">{t("settings.modelConnectionKeyReadFailed")}</p>}
        <ModelConnectionTest
          disabled={!profile || (separate && apiKeyOwner !== provider && !(provider === "openai" && openaiAuthMode === "oauth") && !(provider === "xai" && xaiAuthMode === "oauth"))}
          contextKey={authIdentity}
          request={separate ? { target: "selection", provider, baseUrl: currentProvider.baseUrl, model, apiKey: apiKeyOwner === provider ? apiKey : "", reasoningMode: reasoning, openaiAuthMode, xaiAuthMode } : { ...polishConnection, target: "selection" }}
        />

        <div className="settings-column" style={{ gap: 4 }}>
          <span className="settings-option-desc">{t("settings.selectionTranslationTarget")}</span>
          <TranslationLanguagePicker
            value={translationTarget} maxLength={80} ariaLabel={t("settings.selectionTranslationTarget")}
            control={{ open: picker.isOpen("selectionLanguage"), expanded: picker.isExpanded("selectionLanguage"), toggle: () => picker.toggle("selectionLanguage"), close: picker.close, setRef: picker.setRef("selectionLanguage"), popoverClassName: picker.popoverClass("selectionLanguage") }}
            onSelect={(next) => { if (next) { setTranslationTarget(next); scheduleSave(); } }}
          />
        </div>
        <SettingsDisclosure label={t("settings.selectionCustomPrompt")}>
          <div className="settings-column" style={{ gap: 6 }}>
            <textarea className="settings-input" placeholder={t("settings.selectionCustomPromptPlaceholder")} aria-label={t("settings.selectionCustomPromptLabel")} value={customPrompt} onChange={(e) => { setCustomPrompt(e.target.value); scheduleSave(); }} rows={3} style={{ resize: "vertical", minHeight: 60, fontFamily: "inherit" }} />
            <p className="settings-hint" style={{ margin: 0 }}>{t("settings.selectionCustomPromptHint")}</p>
          </div>
        </SettingsDisclosure>
        <label className="settings-column" style={{ gap: 4 }}>
          <span className="settings-option-desc">{t("settings.selectionExcludedApps")}</span>
          <textarea className="settings-input" rows={4} value={excludedApps} onChange={(e) => { setExcludedApps(e.target.value); scheduleSave(); }} />
          <span className="settings-hint">{t("settings.selectionExcludedAppsHint")}</span>
        </label>
      </div>
    </section>
  );
}
