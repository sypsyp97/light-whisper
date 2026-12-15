import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useExclusivePicker } from "@/hooks/useExclusivePicker";
import { useDebouncedCallback } from "@/hooks/useDebouncedCallback";
import { useModelCatalog } from "@/hooks/useModelCatalog";
import { listAiModels } from "@/api/tauri";
import { hasLlmAuth } from "@/lib/llmAuth";
import { resolveModelId } from "@/lib/llmModelOptions";
import type { OpenaiAuthMode, XaiAuthMode } from "@/types";
import ScreenVisionAuth from "@/components/settings/ScreenVisionAuth";
import ModelConnectionTest from "./ModelConnectionTest";
import { bindPicker, filterModels, ModelComboPicker } from "./SettingsControls";

interface ScreenVisionModelPickerProps {
  model: string;
  provider: string;
  baseUrl: string;
  apiKey: string;
  loggedIn: boolean;
  authIdentity: string;
  openaiAuthMode?: OpenaiAuthMode;
  xaiAuthMode?: XaiAuthMode;
  grokLoggedIn?: boolean;
  providerOptions: Array<{ key: string; label: string }>;
  onProviderChange: (provider: string) => void;
  onApiKeyChange: (value: string) => void;
  onChange: (model: string) => void;
  onBlur: () => void;
  onSelect: (model: string) => void;
}

export default function ScreenVisionModelPicker({
  model, provider, baseUrl, apiKey, loggedIn, authIdentity, openaiAuthMode, xaiAuthMode,
  grokLoggedIn = false, providerOptions, onProviderChange, onApiKeyChange, onChange, onBlur, onSelect,
}: ScreenVisionModelPickerProps) {
  const { t } = useTranslation();
  const picker = useExclusivePicker<"model">();
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const [search, setSearch] = useState("");
  const hasAuth = hasLlmAuth({
    provider, apiKey, openaiAuthMode: openaiAuthMode ?? "api_key", openaiOauthReady: loggedIn,
    xaiAuthMode: xaiAuthMode ?? "api_key", grokOauthReady: grokLoggedIn,
  });
  const requestContext = JSON.stringify([provider, baseUrl, apiKey.trim(), authIdentity, openaiAuthMode, xaiAuthMode, grokLoggedIn]);
  const fetchCatalog = useCallback((silent: boolean) => listAiModels(
    provider, baseUrl || undefined, apiKey.trim(), !silent,
    provider === "openai" ? openaiAuthMode : undefined, provider === "xai" ? xaiAuthMode : undefined,
  ), [apiKey, baseUrl, openaiAuthMode, provider, xaiAuthMode]);
  const { models, loading, error, sourceUrl, refresh: refreshCatalog, reset: resetCatalog } = useModelCatalog({
    context: requestContext, fetchModels: fetchCatalog,
  });
  const filteredModels = useMemo(() => filterModels(models, search), [models, search]);
  const selectedModel = models.find((item) => item.id === model);

  const refresh = useCallback(async (silent = false) => {
    if (!hasAuth) {
      resetCatalog(t(provider === "xai" ? "settings.apiKeyOrGrokLoginMissing" : "settings.apiKeyOrLoginMissing"));
      return;
    }
    await refreshCatalog(silent);
  }, [hasAuth, provider, refreshCatalog, resetCatalog, t]);
  const fetchModels = useDebouncedCallback((silent: boolean) => { void refresh(silent); }, 700);
  useEffect(() => { fetchModels.schedule(true); return fetchModels.cancel; }, [fetchModels, requestContext]);

  const select = (value: string) => {
    const normalized = resolveModelId(value, models);
    if (!normalized) return;
    onSelect(normalized);
    setSearch("");
    picker.close();
  };

  return (
    <div className="settings-column" style={{ gap: 8, width: "100%" }}>
      <div style={{ display: "flex", gap: 8, alignItems: "flex-start" }}>
        <select
          aria-label={t("settings.screenVisionProvider")}
          value={provider}
          onChange={(event) => onProviderChange(event.target.value)}
          className="settings-input"
          style={{ flex: 1, padding: "8px 10px", fontSize: 12 }}
        >
          {providerOptions.map((option) => <option key={option.key} value={option.key}>{option.label}</option>)}
        </select>
        <ModelComboPicker
          binding={bindPicker(picker, "model")}
          shellStyle={{ flex: 1, zIndex: picker.isOpen("model") ? 9 : "auto" }}
          value={model}
          onChange={onChange}
          onBlur={onBlur}
          placeholder={t("settings.screenVisionModelPlaceholder")}
          ariaLabel={t("settings.screenVisionModel")}
          openListLabel={t("settings.openModelList")}
          onToggle={() => { picker.toggle("model"); requestAnimationFrame(() => searchInputRef.current?.focus()); }}
          search={search}
          onSearchChange={setSearch}
          searchPlaceholder={t("settings.searchModelPlaceholder")}
          searchAriaLabel={t("settings.searchModelLabel")}
          searchInputRef={searchInputRef}
          onSelect={select}
          onRefresh={() => { fetchModels.cancel(); void refresh(); }}
          loading={loading}
          fetchingLabel={t("settings.fetching")}
          refreshLabel={t("common.refresh")}
          sourceHint={sourceUrl ? t("settings.modelSourceUrl", { url: sourceUrl }) : t("settings.autoFetchHint")}
          useAsModelLabel={t("settings.useAsModel", { name: search.trim() })}
          useAsModelDesc={t("settings.asCurrentModelName")}
          models={filteredModels}
          defaultOwner={provider}
          emptyText={error || t("settings.noModels")}
          hintAfterPopover
          hint={(
            <p className="settings-hint" style={{ margin: "4px 0 0" }}>
              {error || selectedModel?.ownedBy || (models.length > 0 ? t("settings.availableModels", { count: models.length }) : t("settings.canInputModelName"))}
            </p>
          )}
        />
      </div>
      <ScreenVisionAuth
        provider={provider} openaiAuthMode={openaiAuthMode ?? "api_key"} xaiAuthMode={xaiAuthMode}
        loggedIn={loggedIn} grokLoggedIn={grokLoggedIn} apiKey={apiKey} onChange={onApiKeyChange}
      />
      <ModelConnectionTest contextKey={authIdentity}
        request={{ target: "vision", provider, baseUrl, model, apiKey, openaiAuthMode, xaiAuthMode }} />
    </div>
  );
}
