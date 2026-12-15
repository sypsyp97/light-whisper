import type { ApiFormat, CustomProvider } from "@/types";

export interface LlmReasoningProbeProviderDefaults { baseUrl: string; model: string; apiFormat?: ApiFormat; }
export interface LlmReasoningProbeTarget { provider: string; baseUrl: string; model: string; apiFormat: ApiFormat; }

export function resolveLlmReasoningProbeTarget({
  provider, customBaseUrl, customModel, customProviders, defaults,
}: {
  provider: string; customBaseUrl?: string | null; customModel?: string | null;
  customProviders: CustomProvider[]; defaults: LlmReasoningProbeProviderDefaults;
}): LlmReasoningProbeTarget {
  const custom = customProviders.find((item) => item.id === provider);
  return {
    provider,
    baseUrl: customBaseUrl?.trim() || custom?.base_url || defaults.baseUrl,
    model: customModel?.trim() || custom?.model.trim() || defaults.model,
    apiFormat: custom?.api_format ?? defaults.apiFormat ?? "openai_compat",
  };
}

export function resolveAssistantLlmReasoningProbeTarget({
  assistantUseSeparateModel, polishTarget, llmProvider, effectiveAssistantProvider,
  assistantModel, customBaseUrl, customModel, customProviders, defaults,
}: {
  assistantUseSeparateModel: boolean; polishTarget: LlmReasoningProbeTarget; llmProvider: string;
  effectiveAssistantProvider: string; assistantModel?: string | null; customBaseUrl?: string | null;
  customModel?: string | null; customProviders: CustomProvider[]; defaults: LlmReasoningProbeProviderDefaults;
}): LlmReasoningProbeTarget {
  if (!assistantUseSeparateModel) return polishTarget;
  const shared = effectiveAssistantProvider === llmProvider;
  return resolveLlmReasoningProbeTarget({
    provider: effectiveAssistantProvider,
    customBaseUrl: shared ? customBaseUrl : null,
    customModel: shared ? assistantModel?.trim() || customModel : assistantModel,
    customProviders,
    defaults,
  });
}
