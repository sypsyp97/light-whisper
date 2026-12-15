import { createContext, useContext, useEffect, useMemo, type ReactNode } from "react";
import { useRecording } from "@/hooks/useRecording";
import { useModelStatus } from "@/hooks/useModelStatus";
import { useHotkey } from "@/hooks/useHotkey";
import { setInputMethodCommand, setAiPolishConfig, setInputDevice, setSoundEnabled, setRecordingMode } from "@/api/tauri";
import { readLocalStorage } from "@/lib/storage";
import { INPUT_METHOD_KEY, INPUT_DEVICE_STORAGE_KEY, AI_POLISH_ENABLED_KEY, SOUND_ENABLED_KEY, RECORDING_MODE_KEY } from "@/lib/constants";

type RecordingContextValue =
  & Omit<ReturnType<typeof useRecording>, "error" | "resultMode">
  & Omit<ReturnType<typeof useModelStatus>, "error" | "retry">
  & Omit<ReturnType<typeof useHotkey>, "error" | "diagnostic">
  & {
    recordingError: ReturnType<typeof useRecording>["error"];
    recordingMode: ReturnType<typeof useRecording>["resultMode"];
    modelError: ReturnType<typeof useModelStatus>["error"];
    retryModel: ReturnType<typeof useModelStatus>["retry"];
    hotkeyError: ReturnType<typeof useHotkey>["error"];
    hotkeyDiagnostic: ReturnType<typeof useHotkey>["diagnostic"];
  };

const RecordingContext = createContext<RecordingContextValue | null>(null);

export function RecordingProvider({ children }: { children: ReactNode }) {
  const { error: recordingError, resultMode: recordingMode, ...rec } = useRecording();
  const { error: modelError, retry: retryModel, ...model } = useModelStatus();
  const { error: hotkeyError, diagnostic: hotkeyDiagnostic, ...hotkey } = useHotkey();

  useEffect(() => {
    const storedInputMethod = readLocalStorage(INPUT_METHOD_KEY);
    const storedInputDevice = readLocalStorage(INPUT_DEVICE_STORAGE_KEY);
    const storedSoundEnabled = readLocalStorage(SOUND_ENABLED_KEY);
    const storedRecordingMode = readLocalStorage(RECORDING_MODE_KEY);
    const aiPolishEnabled = readLocalStorage(AI_POLISH_ENABLED_KEY) === "true";

    const tasks: Array<[string, () => Promise<unknown>]> = [];
    if (storedInputMethod === "clipboard") tasks.push(["setInputMethodCommand", () => setInputMethodCommand("clipboard")]);
    if (storedInputDevice != null) tasks.push(["setInputDevice", () => setInputDevice(storedInputDevice)]);
    if (storedSoundEnabled === "false") tasks.push(["setSoundEnabled", () => setSoundEnabled(false)]);
    if (storedRecordingMode === "toggle") tasks.push(["setRecordingMode", () => setRecordingMode(true)]);
    if (aiPolishEnabled) tasks.push(["setAiPolishConfig", () => setAiPolishConfig(aiPolishEnabled)]);
    if (!tasks.length) return;

    Promise.allSettled(tasks.map(([, run]) => run())).then((results) => {
      results.forEach((result, idx) => {
        if (result.status === "rejected") {
          console.error(`[RecordingProvider startup] ${tasks[idx][0]} failed:`, result.reason);
        }
      });
    });
  }, []);

  const {
    polishAuditWarning, isStarting, isRecording, isProcessing, polishStage, startRecording, stopRecording, cancelPolish,
    transcriptionResult, setTranscriptionResult, originalAsrText, editBaselineText, setEditBaselineText,
    durationSec, charCount, detectedLanguage, editGrabStatus, timing, history,
  } = rec;
  const { stage, isReady, device, gpuName, downloadProgress, downloadMessage, isDownloading, downloadModels, cancelDownload } = model;
  const { hotkeyDisplay, setHotkey } = hotkey;

  const contextValue = useMemo<RecordingContextValue>(() => ({
    polishAuditWarning, isStarting, isRecording, isProcessing, polishStage, startRecording, stopRecording, cancelPolish,
    recordingError, transcriptionResult, setTranscriptionResult, originalAsrText, editBaselineText, setEditBaselineText,
    durationSec, charCount, detectedLanguage, editGrabStatus, timing, history, recordingMode,
    stage, isReady, device, gpuName, downloadProgress, downloadMessage, isDownloading, modelError,
    downloadModels, cancelDownload, retryModel, hotkeyDisplay, hotkeyError, setHotkey, hotkeyDiagnostic,
  }), [
    polishAuditWarning, isStarting, isRecording, isProcessing, polishStage, startRecording, stopRecording, cancelPolish,
    recordingError, transcriptionResult, setTranscriptionResult, originalAsrText, editBaselineText, setEditBaselineText,
    durationSec, charCount, detectedLanguage, editGrabStatus, timing, history, recordingMode,
    stage, isReady, device, gpuName, downloadProgress, downloadMessage, isDownloading, modelError,
    downloadModels, cancelDownload, retryModel, hotkeyDisplay, hotkeyError, setHotkey, hotkeyDiagnostic,
  ]);

  return <RecordingContext.Provider value={contextValue}>{children}</RecordingContext.Provider>;
}

export function useRecordingContext() {
  const ctx = useContext(RecordingContext);
  if (!ctx) throw new Error("useRecordingContext must be used within RecordingProvider");
  return ctx;
}
