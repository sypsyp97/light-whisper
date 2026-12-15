import { useCallback, useEffect } from "react";
import type { AiModelListPayload } from "@/types";
import { useDebouncedCallback } from "@/hooks/useDebouncedCallback";
import { useModelCatalog } from "@/hooks/useModelCatalog";

type ModelFetcher = (silent: boolean) => Promise<AiModelListPayload>;

interface UseModelDiscoveryOptions {
  polishModelsContext: string;
  polishHasAuth: boolean;
  polishMissingAuthMessage: string;
  fetchPolishModels: ModelFetcher;
  assistantModelsContext: string;
  assistantHasAuth: boolean;
  assistantUseSeparateModel: boolean;
  assistantSharesPolishModels: boolean;
  fetchAssistantModels: ModelFetcher;
}

export function useModelDiscovery({
  polishModelsContext, polishHasAuth, polishMissingAuthMessage, fetchPolishModels,
  assistantModelsContext, assistantHasAuth, assistantUseSeparateModel, assistantSharesPolishModels, fetchAssistantModels,
}: UseModelDiscoveryOptions) {
  const polish = useModelCatalog({ context: polishModelsContext, fetchModels: fetchPolishModels });
  const assistant = useModelCatalog({ context: assistantModelsContext, fetchModels: fetchAssistantModels });

  const refreshAiModels = useCallback(async (silent = false) => {
    if (!polishHasAuth) { polish.reset(polishMissingAuthMessage); return; }
    await polish.refresh(silent);
  }, [polishHasAuth, polishMissingAuthMessage, polish.refresh, polish.reset]);
  const aiModelsFetch = useDebouncedCallback((silent: boolean) => { void refreshAiModels(silent); }, 700);

  const refreshAssistantModels = useCallback(async (silent = false) => {
    if (assistantSharesPolishModels) { assistant.share(polish.models); return; }
    if (!assistantHasAuth) { assistant.reset(); return; }
    await assistant.refresh(silent);
  }, [polish.models, assistantHasAuth, assistantSharesPolishModels, assistant.refresh, assistant.reset, assistant.share]);
  const assistantModelsFetch = useDebouncedCallback((silent: boolean) => { void refreshAssistantModels(silent); }, 700);

  useEffect(() => {
    if (!polishHasAuth) { aiModelsFetch.cancel(); polish.reset(); return; }
    aiModelsFetch.schedule(true);
    return aiModelsFetch.cancel;
  }, [aiModelsFetch, polishHasAuth, polishModelsContext, polish.reset]);

  const sharedAssistantModels = assistantSharesPolishModels ? polish.models : null;
  useEffect(() => {
    if (!assistantUseSeparateModel || (sharedAssistantModels === null && !assistantHasAuth)) {
      assistantModelsFetch.cancel();
      assistant.reset();
      return;
    }
    if (sharedAssistantModels !== null) { assistant.share(sharedAssistantModels); return; }
    assistantModelsFetch.schedule(true);
    return assistantModelsFetch.cancel;
  }, [assistantHasAuth, assistantModelsContext, assistantModelsFetch, assistantUseSeparateModel, assistant.reset, sharedAssistantModels, assistant.share]);

  const refreshAiModelsNow = useCallback(() => { aiModelsFetch.cancel(); return refreshAiModels(); }, [aiModelsFetch, refreshAiModels]);
  const refreshAssistantModelsNow = useCallback(() => { assistantModelsFetch.cancel(); return refreshAssistantModels(); }, [assistantModelsFetch, refreshAssistantModels]);
  const invalidateModels = useCallback(({ clearPolish, clearAssistant }: { clearPolish: boolean; clearAssistant: boolean }) => {
    if (clearPolish) { aiModelsFetch.cancel(); polish.reset(); }
    if (clearAssistant) { assistantModelsFetch.cancel(); assistant.reset(); }
  }, [aiModelsFetch, assistantModelsFetch, assistant.reset, polish.reset]);

  return {
    aiModels: polish.models, aiModelsError: polish.error, aiModelsLoading: polish.loading, aiModelsSourceUrl: polish.sourceUrl,
    assistantModels: assistant.models, assistantModelsError: assistant.error, assistantModelsLoading: assistant.loading,
    invalidateModels, refreshAiModels, refreshAiModelsNow, refreshAssistantModels, refreshAssistantModelsNow,
  };
}
