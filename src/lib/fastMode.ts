import type { OpenaiAuthMode } from "@/types";

export interface FastModeToggleGate {
  scope: "polish" | "assistant";
  loggedIn: boolean;
  authMode: OpenaiAuthMode;
  llmProvider: string;
  effectiveAssistantProvider: string;
}

export interface EffectiveAssistantProviderGate {
  assistantUseSeparateModel: boolean;
  assistantProvider?: string | null;
  llmProvider: string;
  availableProviders?: readonly string[];
}

export interface AssistantProviderPersistInput {
  assistantUseSeparateModel: boolean;
  assistantProvider?: string | null;
  availableProviders?: readonly string[];
}

export interface AssistantModelStateInput {
  assistantUseSeparateModel: boolean;
  savedAssistantModel?: string | null;
  polishModel: string;
  assistantDefaultModel: string;
}

export interface AssistantProviderChangeModelInput {
  nextAssistantProvider: string;
  polishProvider: string;
  polishModel: string;
  nextProviderDefaultModel: string;
}

export interface AssistantModelToggleStateInput {
  enabled: boolean;
  previousAssistantUseSeparateModel: boolean;
  assistantProvider?: string | null;
  availableProviders?: readonly string[];
  savedAssistantModel?: string | null;
  polishModel: string;
  assistantDefaultModel: string;
}

export interface AssistantModelToggleState {
  assistantModel: string;
  assistantProviderState: string;
  assistantProviderToPersist: string | null;
}

export interface AssistantModelForPolishProviderChangeInput {
  assistantUseSeparateModel: boolean;
  assistantProviderToPersist?: string | null;
  savedAssistantModel?: string | null;
  nextPolishModel: string;
  assistantDefaultModel: string;
}

const hasProvider = (provider: string | undefined, available?: readonly string[]) =>
  Boolean(provider && (!available || available.includes(provider)));

export const resolveEffectiveAssistantProvider = (gate: EffectiveAssistantProviderGate): string => {
  const provider = gate.assistantProvider?.trim();
  return gate.assistantUseSeparateModel && hasProvider(provider, gate.availableProviders) ? provider! : gate.llmProvider;
};

export const resolveAssistantProviderToPersist = (input: AssistantProviderPersistInput): string | null => {
  const provider = input.assistantProvider?.trim();
  return input.assistantUseSeparateModel && hasProvider(provider, input.availableProviders) ? provider! : null;
};

export const resolveAssistantModelState = (input: AssistantModelStateInput): string =>
  (input.assistantUseSeparateModel ? input.savedAssistantModel?.trim() : input.polishModel.trim()) || input.assistantDefaultModel;

export const resolveAssistantModelForProviderChange = (input: AssistantProviderChangeModelInput): string =>
  input.nextAssistantProvider === input.polishProvider ? (input.polishModel.trim() || input.nextProviderDefaultModel) : input.nextProviderDefaultModel;

export function resolveAssistantModelToggleState(input: AssistantModelToggleStateInput): AssistantModelToggleState {
  const provider = input.assistantProvider?.trim();
  const reuse = Boolean(input.enabled && input.previousAssistantUseSeparateModel && hasProvider(provider, input.availableProviders));
  const assistantProviderToPersist = reuse ? provider ?? null : null;
  return {
    assistantModel: resolveAssistantModelState({
      assistantUseSeparateModel: reuse,
      savedAssistantModel: input.savedAssistantModel,
      polishModel: input.polishModel,
      assistantDefaultModel: input.assistantDefaultModel,
    }),
    assistantProviderState: assistantProviderToPersist ?? "",
    assistantProviderToPersist,
  };
}

export const resolveAssistantModelForPolishProviderChange = (input: AssistantModelForPolishProviderChangeInput): string =>
  !input.assistantUseSeparateModel || !input.assistantProviderToPersist
    ? input.nextPolishModel
    : input.savedAssistantModel?.trim() || input.assistantDefaultModel;

export const shouldShowFastModeToggle = ({ scope, loggedIn, authMode, llmProvider, effectiveAssistantProvider }: FastModeToggleGate): boolean =>
  loggedIn && authMode === "oauth" && (scope === "polish" ? llmProvider === "openai" : effectiveAssistantProvider === "openai" && llmProvider !== "openai");
