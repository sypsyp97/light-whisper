import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";
import { getModelsDir, pickFolder, setModelsDir } from "@/api/tauri";

export function useModelDirectorySettings({ retryModel }: { retryModel: () => void }) {
  const { t } = useTranslation();
  const [modelsDir, setModelsDirState] = useState("");
  const [modelsDirCustom, setModelsDirCustom] = useState(false);
  const [modelsDirMigrating, setModelsDirMigrating] = useState(false);
  const [modelsMigrateMsg, setModelsMigrateMsg] = useState("");

  const refreshModelsDir = useCallback(async () => {
    const info = await getModelsDir();
    setModelsDirState(info.path);
    setModelsDirCustom(info.is_custom);
  }, []);

  useEffect(() => { void refreshModelsDir().catch(() => {}); }, [refreshModelsDir]);

  useEffect(() => {
    const unlisten = listen<{ status: string; message?: string }>("models-migrate-status", ({ payload: { status, message } }) => {
      if (status === "migrating" && message) setModelsMigrateMsg(message);
      else if (status === "completed") setModelsMigrateMsg("");
    });
    return () => { unlisten.then((dispose) => dispose()); };
  }, []);

  const settle = useCallback(async (label: string, onSuccess?: () => void, error?: unknown, failKey?: string) => {
    try { await refreshModelsDir(); } catch (e) { console.error(`Failed to refresh model directory after ${label}:`, e); }
    if (onSuccess) onSuccess();
    retryModel();
    if (failKey) toast.error(error instanceof Error ? error.message : t(failKey));
  }, [refreshModelsDir, retryModel, t]);

  const handleRestoreDefaultModelsDir = useCallback(async () => {
    try {
      setModelsDirMigrating(true);
      const result = await setModelsDir(null, false);
      await settle("successful reset", () => {
        if (result.runtimeWarning) toast.info(result.runtimeWarning);
        else toast.success(t("toast.modelsDirResetDefault"));
      });
    } catch (error) {
      await settle("reset error", undefined, error, "toast.modelsDirResetFailed");
    } finally { setModelsDirMigrating(false); }
  }, [settle, t]);

  const handleChooseModelsDir = useCallback(async () => {
    try {
      const folder = await pickFolder();
      if (!folder) return;
      setModelsDirMigrating(true);
      const result = await setModelsDir(folder, true);
      await settle("successful migration", () => {
        if (result.runtimeWarning) toast.info(result.runtimeWarning);
        else toast.success(t("toast.modelsDirUpdated"));
      });
    } catch (error) {
      await settle("migration error", undefined, error, "toast.modelsDirChangeFailed");
    } finally {
      setModelsDirMigrating(false);
      setModelsMigrateMsg("");
    }
  }, [settle, t]);

  return { handleChooseModelsDir, handleRestoreDefaultModelsDir, modelsDir, modelsDirCustom, modelsDirMigrating, modelsMigrateMsg };
}
