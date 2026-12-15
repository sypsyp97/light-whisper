import { useState, useEffect, useLayoutEffect, useRef, useCallback } from "react";
import { History as HistoryIcon, Settings, Minus, X } from "lucide-react";
import { toast } from "sonner";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useRecordingContext } from "@/contexts/RecordingContext";
import { copyToClipboard, hideMainWindow, submitUserCorrection } from "@/api/tauri";
import TitleBar from "@/components/TitleBar";
import RecordingButton from "@/components/RecordingButton";
import StatusIndicator from "@/components/StatusIndicator";
import TranscriptionResult from "@/components/TranscriptionResult";
import TranscriptionHistory from "@/components/TranscriptionHistory";
import { useDebouncedCallback } from "@/hooks/useDebouncedCallback";
import { useTranslation } from "react-i18next";
import { PADDING, ONBOARDING_DISMISSED_KEY, RECORDING_MODE_KEY } from "@/lib/constants";
import { readLocalStorage, writeLocalStorage } from "@/lib/storage";
import { prefersReducedMotion } from "@/lib/motion";

export default function MainPage({ onNavigate, animClass = "", pendingView = null }: {
  onNavigate: (v: "main" | "settings" | "history") => void;
  animClass?: string;
  pendingView?: "main" | "settings" | "history" | null;
}) {
  const { t } = useTranslation();
  const ctx = useRecordingContext();
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [errorDismissed, setErrorDismissed] = useState(false);
  const [onboardingDismissed, setOnboardingDismissed] = useState(() => readLocalStorage(ONBOARDING_DISMISSED_KEY) === "true");
  const isToggleMode = useRef(readLocalStorage(RECORDING_MODE_KEY) === "toggle").current;
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const resultsRef = useRef<HTMLDivElement>(null);
  const previousResult = useRef<{ id: string; top: number } | null>(null);

  useLayoutEffect(() => {
    const root = resultsRef.current;
    const current = ctx.history[0];
    const card = root?.querySelector<HTMLElement>(".result-card");
    if (!root || !card || !current || current.text !== ctx.transcriptionResult) return;
    const prev = previousResult.current;
    if (prev && prev.id !== current.id && !prefersReducedMotion()) {
      const oldItem = Array.from(root.querySelectorAll<HTMLElement>(".history-item")).find((i) => i.dataset.historyId === prev.id);
      oldItem?.animate?.([{ transform: `translateY(${prev.top - oldItem.getBoundingClientRect().top}px)`, opacity: 0.5 }, { transform: "translateY(0)", opacity: 1 }], { duration: 220, easing: "cubic-bezier(0.16, 1, 0.3, 1)" });
      card.querySelector("textarea")?.animate?.([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: "ease-out" });
    }
    previousResult.current = { id: current.id, top: card.getBoundingClientRect().top };
  }, [ctx.history, ctx.transcriptionResult]);

  useEffect(() => { setErrorDismissed(false); }, [ctx.recordingError, ctx.modelError]);
  useEffect(() => {
    if (ctx.transcriptionResult && !onboardingDismissed) {
      setOnboardingDismissed(true); writeLocalStorage(ONBOARDING_DISMISSED_KEY, "true");
    }
  }, [ctx.transcriptionResult, onboardingDismissed]);
  useEffect(() => () => { if (copyTimerRef.current) clearTimeout(copyTimerRef.current); }, []);

  const correctionSubmit = useDebouncedCallback((prev: string, next: string, raw: string | null) => {
    submitUserCorrection(prev, next, raw).then(() => toast.success(t("toast.correctionRecorded"), { duration: 1500 })).catch(() => toast.error(t("toast.correctionFailed")));
  }, 900, { onUnmount: "flush" });

  const handleCopy = useCallback(async (text: string, id: string) => {
    try {
      await copyToClipboard(text); setCopiedId(id); toast.success(t("common.copiedToClipboard"));
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => { setCopiedId(null); copyTimerRef.current = null; }, 1500);
    } catch { toast.error(t("common.copyFailed")); }
  }, [t]);

  const handleTextChange = useCallback((newText: string) => {
    if (ctx.recordingMode !== "dictation") { ctx.setTranscriptionResult(newText); return; }
    if (ctx.editBaselineText && newText !== ctx.editBaselineText) {
      const prevText = ctx.editBaselineText;
      ctx.setEditBaselineText(newText); ctx.setTranscriptionResult(newText);
      correctionSubmit.schedule(prevText, newText, ctx.originalAsrText);
    }
  }, [correctionSubmit, ctx]);

  const flushAndNavigate = useCallback((target: "main" | "settings" | "history") => {
    const active = document.activeElement;
    if (active instanceof HTMLElement && (active.isContentEditable || active instanceof HTMLTextAreaElement || active instanceof HTMLInputElement)) active.blur();
    correctionSubmit.flush();
    onNavigate(target);
  }, [correctionSubmit, onNavigate]);

  const handleToggleRecording = useCallback(() => {
    if (!ctx.isReady) return;
    if (ctx.isStarting || ctx.isRecording) void ctx.stopRecording();
    else void ctx.startRecording();
  }, [ctx]);

  return (
    <div className="page-root main-page">
      <TitleBar
        title={t("app.title")}
        leftAction={(
          <div className="title-bar-cluster">
            <button aria-label={t("historyPage.open")} aria-busy={pendingView === "history"} className="icon-btn plain" onClick={() => flushAndNavigate("history")}><HistoryIcon size={13} strokeWidth={1.5} /></button>
            <button aria-label={t("common.settings")} aria-busy={pendingView === "settings"} className="icon-btn plain icon-btn-gear" onClick={() => flushAndNavigate("settings")}><Settings size={13} strokeWidth={1.5} /></button>
          </div>
        )}
        rightActions={(
          <>
            <button aria-label={t("common.minimize")} className="icon-btn" onClick={() => getCurrentWindow().minimize()}><Minus size={12} strokeWidth={1.5} /></button>
            <button aria-label={t("common.close")} className="icon-btn" onClick={() => hideMainWindow()}><X size={12} strokeWidth={1.5} /></button>
          </>
        )}
      />
      <div className={`page-content ${animClass}`.trim()} style={{ display: "flex", flexDirection: "column", flex: 1, minHeight: 0, overflow: "hidden" }}>
        <div className="recording-zone" style={{ padding: `24px ${PADDING}px 18px` }}>
          <StatusIndicator
            stage={ctx.stage} isReady={ctx.isReady} isStarting={ctx.isStarting} isRecording={ctx.isRecording}
            isProcessing={ctx.isProcessing} polishStage={ctx.polishStage} device={ctx.device} gpuName={ctx.gpuName}
            downloadProgress={ctx.downloadProgress} downloadMessage={ctx.downloadMessage} isDownloading={ctx.isDownloading}
            downloadModels={ctx.downloadModels} cancelDownload={ctx.cancelDownload}
            onUseOriginal={ctx.recordingMode === "dictation" ? ctx.cancelPolish : undefined}
          >
            <RecordingButton isStarting={ctx.isStarting} isRecording={ctx.isRecording} isProcessing={ctx.isProcessing} isReady={ctx.isReady} onToggle={handleToggleRecording} />
          </StatusIndicator>
        </div>

        {(ctx.recordingError || ctx.modelError) && !errorDismissed && (
          <div className="error-section animate-shake" style={{ margin: `0 ${PADDING}px 8px` }}>
            <div className="error-banner">
              <div className="error-banner-inner">
                <p className="settings-error" style={{ lineHeight: 1.6, flex: 1 }}>{ctx.recordingError || ctx.modelError}</p>
                <button onClick={() => setErrorDismissed(true)} aria-label={t("common.close")} className="error-dismiss-btn"><X size={12} /></button>
              </div>
              {ctx.stage === "error" && <button onClick={ctx.retryModel} className="error-retry-link">{t("common.retry")}</button>}
            </div>
          </div>
        )}

        <div ref={resultsRef} className="results-area" style={{ padding: `12px ${PADDING}px 12px` }}>
          {ctx.polishAuditWarning && (
            <div className="polish-audit-notice" role="status">
              <p>{t("settings.jevAuditWarning")}</p>
              {ctx.originalAsrText && <details><summary>{t("settings.jevAuditOriginal")}</summary><p>{ctx.originalAsrText}</p></details>}
            </div>
          )}
          <TranscriptionResult
            text={ctx.transcriptionResult} originalText={ctx.editBaselineText} isProcessing={ctx.isProcessing}
            processingLabel={ctx.polishStage ? t(`status.${ctx.polishStage}`) : undefined}
            copiedId={copiedId} onCopy={handleCopy} onDraftChange={ctx.setTranscriptionResult} onTextChange={handleTextChange}
            durationSec={ctx.durationSec} charCount={ctx.charCount} detectedLanguage={ctx.detectedLanguage}
            editGrabStatus={ctx.editGrabStatus} timing={ctx.timing}
          />
          <TranscriptionHistory history={ctx.history} currentResult={ctx.transcriptionResult} copiedId={copiedId} onCopy={handleCopy} />
          {!onboardingDismissed && !ctx.transcriptionResult && !ctx.isProcessing && ctx.isReady && ctx.history.length === 0 && (
            <div className="result-card result-card-first animate-fade-in">
              <div className="result-card-header">
                <span className="result-card-title"><span className="result-dot" />{t("main.quickStart")}</span>
                <button aria-label={t("common.close")} className="icon-btn icon-btn-sm" onClick={() => { setOnboardingDismissed(true); writeLocalStorage(ONBOARDING_DISMISSED_KEY, "true"); }}>
                  <X size={12} strokeWidth={1.5} />
                </button>
              </div>
              <div className="onboarding-body">
                <p>{t("main.pressHotkey")} <strong className="onboarding-accent">{ctx.hotkeyDisplay}</strong> {t(isToggleMode ? "main.hotkeyHintToggle" : "main.hotkeyHintHold")}</p>
                <p>{t("main.autoInputHint")}</p>
                <p>{t("main.settingsHint")}</p>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
