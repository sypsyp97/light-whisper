import { useRef, useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Loader2, Copy, Check } from "lucide-react";
import type { EditGrabStatus, TranscriptionTiming } from "@/types";

interface TranscriptionResultProps {
  text: string | null;
  originalText: string | null;
  isProcessing: boolean;
  processingLabel?: string;
  copiedId: string | null;
  onCopy: (text: string, id: string) => void;
  onDraftChange?: (newText: string) => void;
  onTextChange?: (newText: string) => void;
  durationSec: number | null;
  charCount: number | null;
  detectedLanguage?: string | null;
  editGrabStatus?: EditGrabStatus | null;
  timing?: TranscriptionTiming | null;
}

export default function TranscriptionResult({
  text, originalText, isProcessing, processingLabel, copiedId, onCopy, onDraftChange,
  onTextChange, durationSec, charCount, detectedLanguage, editGrabStatus, timing,
}: TranscriptionResultProps) {
  const { t } = useTranslation();
  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const [draftText, setDraftText] = useState(text ?? "");
  const hasStats = Boolean(text && durationSec && durationSec > 0 && charCount);
  const editGrabHintKey = editGrabStatus === "timeout" || editGrabStatus === "empty" ? `result.editGrab.${editGrabStatus}` : null;
  const latencyParts = [
    timing?.asrMs != null && t("result.latency.asr", { ms: timing.asrMs }),
    timing?.polishMs != null && t("result.latency.ai", { ms: timing.polishMs }),
    timing?.totalMs != null && t("result.latency.total", { ms: timing.totalMs }),
  ].filter((p): p is string => Boolean(p));

  useEffect(() => { setDraftText(text ?? ""); }, [text]);

  const handleChange = useCallback((v: string) => { setDraftText(v); onDraftChange?.(v); }, [onDraftChange]);
  const handleBlur = useCallback(() => {
    const edited = draftText.trim();
    const baseline = originalText?.trim() ?? "";
    if (edited && baseline && edited !== baseline) onTextChange?.(edited);
  }, [draftText, originalText, onTextChange]);
  const handleCopy = useCallback(() => {
    onCopy(bodyRef.current?.value.trim() ?? draftText.trim() ?? text ?? "", "original");
  }, [draftText, text, onCopy]);

  return (
    <>
      {text !== null && (
        <div style={{ marginBottom: 12 }} className="animate-slide-up">
          <div className={`result-card${isProcessing ? " result-card-busy" : ""}`} aria-busy={isProcessing}>
            <div className="result-card-header">
              <span className="result-card-title"><span className="result-dot" />{t("result.title")}</span>
              <button aria-label={t("common.copy")} className="icon-btn icon-btn-sm" onClick={handleCopy}>
                {copiedId === "original" ? <span className="animate-check-draw"><Check size={12} /></span> : <Copy size={12} strokeWidth={1.5} />}
              </button>
            </div>
            {isProcessing && (
              <div className="result-processing">
                <Loader2 size={12} className="animate-spin" />
                <span>{processingLabel ?? t("result.recognizingSpeech")}</span>
                <span className="skeleton-shimmer result-processing-line" />
              </div>
            )}
            <textarea
              ref={bodyRef} className="result-card-body" aria-label={t("result.editableTranscription")}
              value={draftText} rows={Math.max(3, draftText.split(/\r?\n/).length)}
              onChange={(e) => handleChange(e.target.value)} onBlur={handleBlur} spellCheck={false}
            />
            {(hasStats || editGrabHintKey || latencyParts.length > 0) && (
              <p className="result-card-stats">
                {hasStats && detectedLanguage && <span className="result-lang-tag">{detectedLanguage}</span>}
                {hasStats && durationSec && charCount && t("result.stats", { chars: charCount, duration: durationSec.toFixed(1), cpm: Math.round((charCount / durationSec) * 60) })}
                {latencyParts.length > 0 && <span className="result-latency">{latencyParts.join(" · ")}</span>}
                {editGrabHintKey && <span className="result-edit-grab-hint">{t(editGrabHintKey)}</span>}
              </p>
            )}
          </div>
        </div>
      )}
      {isProcessing && !text && (
        <div className="animate-fade-in" style={{ marginBottom: 12 }}>
          <div className="result-card result-card-skeleton">
            <div className="skeleton-card-header">
              <Loader2 size={12} className="animate-spin icon-tertiary" strokeWidth={1.75} />
              <span>{processingLabel ?? t("result.recognizingSpeech")}</span>
            </div>
            <div className="skeleton-paragraph">
              {["94%", "78%", "62%"].map((width) => (
                <div key={width} className="skeleton-shimmer skeleton-line" style={{ width }} />
              ))}
            </div>
          </div>
        </div>
      )}
    </>
  );
}
