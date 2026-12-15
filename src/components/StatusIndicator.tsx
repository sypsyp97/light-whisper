import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Cpu, Globe, Download, Undo2 } from "lucide-react";
import type { ModelStage } from "@/hooks/useModelStatus";
import type { PolishStage } from "@/hooks/useRecording";

interface StatusIndicatorProps {
  stage: ModelStage;
  isReady: boolean;
  isStarting: boolean;
  isRecording: boolean;
  isProcessing: boolean;
  polishStage?: PolishStage | null;
  device: string | null;
  gpuName: string | null;
  downloadProgress: number;
  downloadMessage: string | null;
  isDownloading: boolean;
  downloadModels: () => void;
  cancelDownload: () => void;
  onUseOriginal?: () => void;
  children?: ReactNode;
}

const getLoadingProgress = (message: string | null): number | null => {
  const value = Number(message?.match(/(\d{1,3})%/)?.[1]);
  return Number.isFinite(value) ? Math.max(0, Math.min(100, value)) : null;
};

export default function StatusIndicator({
  stage, isReady, isStarting, isRecording, isProcessing, polishStage = null,
  device, gpuName, downloadProgress, downloadMessage,
  isDownloading, downloadModels, cancelDownload, onUseOriginal, children,
}: StatusIndicatorProps) {
  const { t } = useTranslation();
  const statusText = isStarting ? t("status.connectingMicrophone")
    : isRecording ? t("status.listening")
    : isProcessing ? t(polishStage ? `status.${polishStage}` : "status.recognizing")
    : isReady ? t("status.clickToStart")
    : stage === "downloading" ? (downloadProgress > 1 ? t("status.downloadingModel", { progress: Math.round(downloadProgress) }) : (downloadMessage ?? t("status.downloadPreparing")))
    : stage === "need_download" ? t("status.needDownload")
    : stage === "need_repair" ? t("status.needRepair")
    : stage === "loading" ? (downloadMessage || t("status.modelLoading"))
    : t("status.preparing");
  const determinate = stage === "downloading"
    ? (downloadProgress > 1 ? downloadProgress : null)
    : stage === "loading" ? getLoadingProgress(downloadMessage) : null;

  return (
    <>
      {children}
      <p role="status" aria-live="polite" className="status-text">{statusText}</p>
      {device && (
        <span className="recording-device">
          {device === "cloud" ? <Globe size={11} aria-hidden="true" /> : <Cpu size={11} aria-hidden="true" />}
          {device === "cloud" ? t("status.online") : device === "cuda" || device === "gpu" ? (gpuName || "GPU") : "CPU"}
        </span>
      )}
      {isProcessing && onUseOriginal && (
        <button type="button" className="btn-ghost-sm recording-use-original" onClick={onUseOriginal}>
          <Undo2 size={13} aria-hidden="true" /> {t("recording.useOriginal")}
        </button>
      )}
      {(stage === "need_download" || stage === "need_repair") && !isDownloading && (
        <button onClick={() => downloadModels()} className="btn-primary btn-primary-sm" style={{ marginTop: 4 }}>
          <Download size={12} /> {t(stage === "need_repair" ? "status.repairModels" : "status.startDownload")}
        </button>
      )}
      {stage === "need_download" && isDownloading && (
        <div className="download-info">
          <span>{t("status.anotherDownloading")}</span>
          <button onClick={() => cancelDownload()} className="btn-ghost-sm">{t("status.cancelDownload")}</button>
        </div>
      )}
      {(stage === "downloading" || stage === "loading") && (
        <div className="download-progress">
          <div
            role="progressbar"
            aria-valuenow={determinate !== null ? Math.round(determinate) : undefined}
            aria-valuemin={0} aria-valuemax={100}
            className={`download-progress-track${determinate !== null && determinate >= 100 ? " progress-complete" : ""}`}
          >
            {determinate !== null
              ? <div style={{ height: "100%", background: determinate >= 100 ? "var(--color-success)" : "var(--color-accent)", borderRadius: 4, transition: "width 0.5s ease, background 0.3s ease", width: `${determinate}%` }} />
              : <div className="download-pulse-bar" />}
          </div>
          {stage === "downloading" && (
            <button onClick={() => cancelDownload()} className="btn-ghost-sm">{t("status.cancelDownload")}</button>
          )}
        </div>
      )}
    </>
  );
}
