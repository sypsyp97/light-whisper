import { useCallback, useEffect, useRef, useState } from "react";
import { Check, Copy, LoaderCircle, MoveDiagonal2, Replace } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import {
  cancelSelectionAction, copySelection, getSelectionOverlayState, hideSelectionAssistant,
  replaceSelection, resizeSelectionWindow, runSelectionAction, searchSelection, startSelectionWindowDrag,
} from "@/api/tauri";
import { useTheme } from "@/hooks/useTheme";
import { SelectionToolbar, type SelectionToolbarAction } from "@/features/selection-assistant/SelectionToolbar";
import { SelectionResult } from "@/features/selection-assistant/SelectionResult";
import "@/styles/selection.css";

type AiAction = "translate" | "explain" | "optimize";
interface ResultContext { action: AiAction; sourceText: string; version: number; }
interface SelectionStreamEvent { status?: string; sessionId?: number; chunk?: string; }

let lastSelectionRequestId = Date.now() * 1_000;
const nextSelectionRequestId = () => (lastSelectionRequestId = Math.max(lastSelectionRequestId + 1, Date.now() * 1_000));
const errorMessage = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

async function waitForStreamListener(ready: Promise<void>) {
  let id: number | undefined;
  await Promise.race([ready, new Promise<void>((resolve) => { id = window.setTimeout(resolve, 250); })]);
  if (id !== undefined) window.clearTimeout(id);
}

export default function SelectionOverlay() {
  const { t } = useTranslation();
  useTheme();
  const [selectedText, setSelectedText] = useState("");
  const [selectionVersion, setSelectionVersion] = useState(0);
  const [result, setResult] = useState("");
  const [resultContext, setResultContext] = useState<ResultContext | null>(null);
  const [error, setError] = useState("");
  const [loadingAction, setLoadingAction] = useState<AiAction | null>(null);
  const [replacing, setReplacing] = useState(false);
  const [sourceCopied, setSourceCopied] = useState(false);
  const [resultCopied, setResultCopied] = useState(false);
  const requestGenerationRef = useRef(0);
  const activeRequestIdRef = useRef<number | null>(null);
  const streamListenerReadyRef = useRef<Promise<void>>(Promise.resolve());
  const cancellationInFlightRef = useRef<Promise<void> | null>(null);
  const expanded = Boolean(loadingAction || result || error);

  const requestSelectionCancellation = useCallback(() => {
    if (cancellationInFlightRef.current) return cancellationInFlightRef.current;
    const task = cancelSelectionAction().catch(() => false).then(() => undefined);
    cancellationInFlightRef.current = task;
    void task.then(() => { if (cancellationInFlightRef.current === task) cancellationInFlightRef.current = null; });
    return task;
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    streamListenerReadyRef.current = listen<SelectionStreamEvent>("selection-stream", ({ payload: { status, sessionId, chunk } }) => {
      if (typeof sessionId !== "number" || !Number.isSafeInteger(sessionId) || sessionId !== activeRequestIdRef.current) return;
      if (status === "reset") { setResult(""); return; }
      if (status === "streaming" && typeof chunk === "string" && chunk) setResult((cur) => cur + chunk);
    }).then((stop) => { if (disposed) stop(); else unlisten = stop; }).catch(() => undefined);
    return () => { disposed = true; activeRequestIdRef.current = null; unlisten?.(); };
  }, []);

  useEffect(() => {
    let disposed = false;
    let lastVersion = 0;
    let unlisten: (() => void) | undefined;
    let fallbackTimer: number | undefined;
    type SelectionState = NonNullable<Awaited<ReturnType<typeof getSelectionOverlayState>>>;
    const applySelection = async (payload: SelectionState | null) => {
      if (disposed || !payload || payload.version <= lastVersion) return;
      lastVersion = payload.version;
      const hadActive = activeRequestIdRef.current !== null;
      requestGenerationRef.current += 1; activeRequestIdRef.current = null;
      if (hadActive) void requestSelectionCancellation();
      await (cancellationInFlightRef.current ?? Promise.resolve());
      if (disposed || payload.version !== lastVersion) return;
      setSelectedText(payload.text); setSelectionVersion(payload.version); setResult(""); setResultContext(null);
      setError(""); setReplacing(false); setSourceCopied(false); setResultCopied(false); setLoadingAction(null);
      void resizeSelectionWindow(false).catch(() => undefined);
    };
    const snapshot = async (fallback: boolean) => {
      if (disposed) return;
      await applySelection(await getSelectionOverlayState().catch(() => null));
      if (fallback && !disposed) fallbackTimer = window.setTimeout(() => { void snapshot(true); }, 1_000);
    };
    void listen<SelectionState>("selection-detected", (e) => { void applySelection(e.payload); })
      .then((stop) => { if (disposed) { stop(); return; } unlisten = stop; void snapshot(false); })
      .catch(() => { void snapshot(true); });
    return () => { disposed = true; unlisten?.(); window.clearTimeout(fallbackTimer); };
  }, [requestSelectionCancellation]);

  const close = useCallback(async () => {
    requestGenerationRef.current += 1; activeRequestIdRef.current = null;
    void requestSelectionCancellation();
    await Promise.allSettled([hideSelectionAssistant(), getCurrentWindow().hide()]);
  }, [requestSelectionCancellation]);

  const runAiAction = useCallback(async (action: AiAction) => {
    if (!selectedText.trim() || loadingAction) return;
    const gen = ++requestGenerationRef.current;
    const reqId = nextSelectionRequestId();
    activeRequestIdRef.current = reqId;
    const [sourceText, version] = [selectedText, selectionVersion];
    setLoadingAction(action); setError(""); setResult(""); setResultContext(null); setResultCopied(false);
    try {
      if (!expanded) await resizeSelectionWindow(true);
      await (cancellationInFlightRef.current ?? Promise.resolve());
      await waitForStreamListener(streamListenerReadyRef.current);
      if (gen !== requestGenerationRef.current) return;
      const content = (await runSelectionAction(action, sourceText, reqId)).trim();
      if (gen !== requestGenerationRef.current) return;
      setResult(content); setResultContext(content ? { action, sourceText, version } : null);
    } catch (e) {
      if (gen === requestGenerationRef.current) { setResult(""); setResultContext(null); setError(errorMessage(e)); }
    } finally {
      if (gen === requestGenerationRef.current) { activeRequestIdRef.current = null; setLoadingAction(null); }
    }
  }, [expanded, loadingAction, selectedText, selectionVersion]);

  const cancelActiveRequest = useCallback(() => {
    const gen = ++requestGenerationRef.current;
    activeRequestIdRef.current = null; setResult(""); setResultContext(null); setError("");
    void requestSelectionCancellation().then(() => {
      if (requestGenerationRef.current !== gen) return;
      setLoadingAction(null); void resizeSelectionWindow(false).catch(() => undefined);
    });
  }, [requestSelectionCancellation]);

  const copyText = useCallback(async (value: string, setFlag: (v: boolean) => void, expandOnError: boolean) => {
    if (!value) return;
    try { await copySelection(value); setFlag(true); window.setTimeout(() => setFlag(false), 1200); }
    catch (e) { setError(errorMessage(e)); if (expandOnError) await resizeSelectionWindow(true).catch(() => undefined); }
  }, []);
  const handleSearch = useCallback(async () => {
    if (!selectedText) return;
    try { await searchSelection(selectedText); await close(); }
    catch (e) { setError(errorMessage(e)); await resizeSelectionWindow(true).catch(() => undefined); }
  }, [close, selectedText]);
  const replaceResult = useCallback(async () => {
    if (!result || resultContext?.action !== "optimize" || replacing) return;
    setReplacing(true); setError("");
    try { await replaceSelection({ replacementText: result, sourceText: resultContext.sourceText, version: resultContext.version }); await close(); }
    catch (e) { setError(errorMessage(e)); }
    finally { setReplacing(false); }
  }, [close, replacing, result, resultContext]);
  const handleToolbarAction = useCallback((action: SelectionToolbarAction) => {
    if (action === "copy") void copyText(selectedText, setSourceCopied, true);
    else if (action === "search") void handleSearch();
    else void runAiAction(action);
  }, [copyText, handleSearch, runAiAction, selectedText]);
  const startWindowDrag = useCallback(() => { void getCurrentWindow().startDragging().catch(() => startSelectionWindowDrag()); }, []);
  const stopPointer = (e: React.PointerEvent) => e.stopPropagation();

  return (
    <div className={`selection-overlay ${expanded ? "selection-overlay-expanded" : ""}`} onPointerDown={(e) => { if (e.target === e.currentTarget) void close(); }}>
      <section className="selection-panel" onPointerDown={stopPointer}>
        <SelectionToolbar
          selectionText={selectedText} onAction={handleToolbarAction} onStartDrag={startWindowDrag} onClose={() => { void close(); }}
          copied={sourceCopied} busy={Boolean(loadingAction)}
          labels={{
            toolbar: t("selection.toolbarLabel"), selected: t("selection.selected"), drag: t("selection.drag"),
            translate: t("selection.translate"), explain: t("selection.explain"), optimize: t("selection.optimize"),
            copy: t("selection.copy"), copied: t("selection.copied"), search: t("selection.search"), close: t("common.close"),
          }}
        />
        {expanded && (
          <div className="selection-result" aria-live="polite" onPointerDown={stopPointer}>
            <div className="selection-result-header" onPointerDown={(e) => { if (e.button === 0) { e.stopPropagation(); startWindowDrag(); } }}>
              <span>{loadingAction ? t(`selection.${loadingAction}Working`) : error ? t("selection.error") : t("selection.result")}</span>
              {loadingAction ? (
                <button type="button" className="selection-result-action" onPointerDown={stopPointer} onClick={cancelActiveRequest}>{t("common.cancel")}</button>
              ) : result ? (
                <div className="selection-result-actions">
                  <button type="button" disabled={replacing} className="selection-result-action selection-copy-result" onPointerDown={stopPointer} onClick={() => void copyText(result, setResultCopied, false)}>
                    {resultCopied ? <Check size={14} /> : <Copy size={14} />}{t(resultCopied ? "selection.copied" : "selection.copyResult")}
                  </button>
                  {resultContext?.action === "optimize" && (
                    <button type="button" disabled={replacing} className="selection-result-action selection-replace-result" onPointerDown={stopPointer} onClick={() => void replaceResult()}>
                      {replacing ? <LoaderCircle size={14} /> : <Replace size={14} />}{t(replacing ? "selection.replaceWorking" : "selection.replaceResult")}
                    </button>
                  )}
                </div>
              ) : null}
            </div>
            {error ? <div className="selection-error">{error}</div>
              : loadingAction && !result ? <div className="selection-loading"><LoaderCircle size={18} />{t("selection.workingHint")}</div>
              : <SelectionResult content={result} streaming={Boolean(loadingAction)} />}
            <button type="button" tabIndex={-1} className="selection-resize-handle" aria-label={t("selection.resize")} title={t("selection.resize")}
              onPointerDown={(e) => { if (e.button === 0) { e.stopPropagation(); void getCurrentWindow().startResizeDragging("SouthEast"); } }}>
              <MoveDiagonal2 size={14} aria-hidden="true" />
            </button>
          </div>
        )}
      </section>
    </div>
  );
}
