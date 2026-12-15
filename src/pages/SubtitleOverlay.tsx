import {
  lazy, Suspense, useState, useEffect, useLayoutEffect, useRef, useCallback,
  type FormEvent, type KeyboardEvent, type MouseEvent, type UIEvent,
} from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { Copy, ExternalLink, MessageCircle, Send, X } from "lucide-react";
import { searchNoticeKey } from "@/lib/searchNotice";
import GoogleSearchEntryPoint from "@/features/assistant/GoogleSearchEntryPoint";
import {
  cancelAssistantConversation, continueAssistantConversation, copyToClipboard, getRecordingSnapshot,
  hideSubtitleWindow, openAssistantSource, retryAssistantRequest,
  type AssistantConversationTurn, type RecordingOutcomeKind, type RecordingSnapshot,
} from "@/api/tauri";
import { readLocalStorage } from "@/lib/storage";
import { THEME_STORAGE_KEY, LANGUAGE_STORAGE_KEY } from "@/lib/constants";
import { useSmoothText, segmentGraphemes } from "@/hooks/useSmoothText";
import { prefersReducedMotion } from "@/lib/motion";
import "@/i18n";
import "../styles/theme.css";
import "../styles/subtitle.css";

const MarkdownContent = lazy(() => import("@/components/MarkdownContent"));

interface RecordingState {
  sessionId?: number; revision?: number; phase?: RecordingSnapshot["phase"];
  isStarting?: boolean; isRecording: boolean; isProcessing: boolean; mode?: "dictation" | "assistant";
}
interface TranscriptionResult {
  sessionId?: number; text: string; interim?: boolean; stableText?: string; tentativeText?: string;
  polished?: boolean; mode?: "dictation" | "assistant";
}
interface InterimSegments { stableText: string; tentativeText: string; }
interface LiveInterimSegments extends InterimSegments { sessionId: number; legacy?: boolean; }
interface RecordingOutcome {
  sessionId?: number; revision?: number; outcome: RecordingOutcomeKind; mode?: "dictation" | "assistant"; detail?: string;
}
interface AssistantSource { title: string; url: string; publishedDate?: string | null; }
interface AssistantStreamEvent {
  sessionId?: number; chunk?: string; status?: string; request?: string; message?: string;
  source?: AssistantSource; sources?: AssistantSource[]; googleSearchEntryPoint?: string | null;
  query?: string; searchProvider?: "model_native" | "exa" | "tavily" | "google" | "bing" | "keenable";
  elapsedMs?: number; searchElapsedMs?: number | null; webSearchEnabled?: boolean;
}
interface ConversationMessage extends AssistantConversationTurn {
  id: number; sources?: AssistantSource[]; googleSearchEntryPoint?: string;
}

type Phase = "idle" | "starting" | "recording" | "processing" | "searching" | "polishing" | "result" | "outcome";
const RESULT_FADE_DELAY_MS = 2000;
const API_WARNING_FADE_DELAY_MS = 8000;
const OUTCOME_FADE_DELAY_MS = 1500;
const OUTCOME_CLEANUP_DELAY_MS = OUTCOME_FADE_DELAY_MS + 400;
const QUICK_CANCEL_CLEANUP_DELAY_MS = 400;
const WAVEFORM_BAR_COUNT = 9;
const EMPTY_WAVEFORM_BARS = Array.from({ length: WAVEFORM_BAR_COUNT }, () => 0);

const isValidSessionId = (v: unknown): v is number => typeof v === "number" && Number.isSafeInteger(v) && v > 0;
const isValidRevision = (v: unknown): v is number => typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
const isRecordingOutcomeKind = (v: unknown): v is RecordingOutcomeKind =>
  v === "too_short" || v === "no_speech" || v === "asr_error" || v === "processing_error" || v === "start_error";
const normalizeWaveformBars = (bars: number[]) =>
  Array.from({ length: WAVEFORM_BAR_COUNT }, (_, i) => Number.isFinite(bars[i]) ? Math.min(1, Math.max(0, bars[i])) : 0);

function useTauriEvent<T>(event: string, handler: (payload: T) => void, onError?: () => void) {
  const handlerRef = useRef(handler);
  handlerRef.current = handler;
  const errorRef = useRef(onError);
  errorRef.current = onError;
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<T>(event, ({ payload }) => { if (!disposed) handlerRef.current(payload); })
      .then((stop) => { if (disposed) stop(); else unlisten = stop; })
      .catch(() => { if (!disposed) errorRef.current?.(); });
    return () => { disposed = true; unlisten?.(); };
  }, [event]);
}

function SubtitleWaveform({ sessionId, assistant, acceptsSample }: {
  sessionId: number; assistant: boolean; acceptsSample: (sessionId: number) => boolean;
}) {
  const [bars, setBars] = useState(EMPTY_WAVEFORM_BARS);
  useTauriEvent<{ sessionId?: number; bars: number[] }>("waveform", (payload) => {
    if (sessionId > 0 && payload.sessionId === sessionId && acceptsSample(sessionId)) {
      setBars(normalizeWaveformBars(payload.bars));
    }
  });
  return (
    <span className={`subtitle-waveform-indicator${assistant ? " is-assistant" : ""}`}>
      {bars.map((level, i) => (
        <span key={i} className="subtitle-waveform-indicator-bar" style={{ transform: `scaleY(${Math.max(0.125, level)})` }} />
      ))}
    </span>
  );
}

function legacyInterimSegments(previousText: string, text: string): InterimSegments {
  let boundary = 0;
  if (previousText) {
    const previous = segmentGraphemes(previousText);
    for (const [i, grapheme] of segmentGraphemes(text).entries()) {
      if (grapheme !== previous[i]) break;
      boundary += grapheme.length;
    }
  }
  return { stableText: text.slice(0, boundary), tentativeText: text.slice(boundary) };
}

function validInterimSegments({ stableText, tentativeText, text }: TranscriptionResult): InterimSegments | null {
  if (typeof stableText !== "string" || typeof tentativeText !== "string" || `${stableText}${tentativeText}` !== text) return null;
  let boundary = 0;
  for (const grapheme of segmentGraphemes(text)) {
    const next = boundary + grapheme.length;
    if (next > stableText.length) break;
    boundary = next;
  }
  return { stableText: text.slice(0, boundary), tentativeText: text.slice(boundary) };
}

function mergeAssistantSources(current: AssistantSource[], incoming: AssistantSource[]): AssistantSource[] {
  const merged = [...current];
  const seen = new Set(current.map((s) => s.url));
  for (const s of incoming) {
    if (!s?.url || seen.has(s.url)) continue;
    seen.add(s.url);
    merged.push(s);
  }
  return merged.slice(0, 10);
}

export default function SubtitleOverlay() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [text, setText] = useState("");
  const [polishFlash, setPolishFlash] = useState(false);
  const [interimSegments, setInterimSegments] = useState<LiveInterimSegments | null>(null);
  const [fadingOut, setFadingOut] = useState(false);
  const [outcome, setOutcome] = useState<RecordingOutcomeKind | null>(null);
  const [streamTokens, setStreamTokens] = useState(0);
  const [mode, setMode] = useState<"dictation" | "assistant">("dictation");
  const [capsuleSessionId, setCapsuleSessionId] = useState(0);
  const [assistantCopied, setAssistantCopied] = useState(false);
  const [assistantRequest, setAssistantRequest] = useState("");
  const [assistantSources, setAssistantSources] = useState<AssistantSource[]>([]);
  const [assistantGoogleSearchEntryPoint, setAssistantGoogleSearchEntryPoint] = useState("");
  const [assistantSearchError, setAssistantSearchError] = useState<string | null>(null);
  const [apiWarning, setApiWarning] = useState<string | null>(null);
  const apiWarningRef = useRef<string | null>(null);
  const [assistantSearchQuery, setAssistantSearchQuery] = useState("");
  const [assistantSearchProvider, setAssistantSearchProvider] = useState<string | null>(null);
  const [assistantSearchElapsedMs, setAssistantSearchElapsedMs] = useState<number | null>(null);
  const [assistantElapsedMs, setAssistantElapsedMs] = useState<number | null>(null);
  const [assistantRetryBusy, setAssistantRetryBusy] = useState(false);
  const [conversationOpen, setConversationOpen] = useState(false);
  const [conversationMessages, setConversationMessages] = useState<ConversationMessage[]>([]);
  const [conversationInput, setConversationInput] = useState("");
  const [conversationBusy, setConversationBusy] = useState(false);
  const [conversationDraft, setConversationDraft] = useState("");
  const [conversationError, setConversationError] = useState<string | null>(null);

  const smoothText = useSmoothText(mode === "assistant" ? text : "", {
    enabled: mode === "assistant" && !interimSegments && phase !== "result",
  });
  const tentativeRef = useRef<HTMLSpanElement>(null);
  const latestSessionIdRef = useRef(0);
  const finalTranscriptionSessionIdRef = useRef(0);
  const latestRevisionRef = useRef(-1);
  const pairedOutcomeRevisionRef = useRef<{ sessionId: number; revision: number } | null>(null);
  const terminalSessionIdRef = useRef(0);
  const phaseRef = useRef<Phase>("idle");
  const fadeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const cleanupTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const assistantTextRef = useRef<HTMLDivElement | null>(null);
  const conversationListRef = useRef<HTMLDivElement | null>(null);
  const conversationInputRef = useRef<HTMLTextAreaElement | null>(null);
  const conversationInitialResponseRef = useRef("");
  const conversationDraftRef = useRef("");
  const conversationTurnSourcesRef = useRef<AssistantSource[]>([]);
  const conversationTurnGoogleSearchEntryPointRef = useRef("");
  const conversationMessageIdRef = useRef(0);
  const conversationOpenRef = useRef(false);
  const conversationRequestGenerationRef = useRef(0);
  const assistantRetryGenerationRef = useRef(0);
  const conversationShouldAutoScrollRef = useRef(true);
  const shouldAutoScrollRef = useRef(true);
  const assistantPanelActive = mode === "assistant" && (phase === "searching" || phase === "polishing" || phase === "result" || (phase === "outcome" && text.trim().length > 0));
  const interactiveAssistantResult = mode === "assistant" && phase === "result" && text.trim().length > 0;
  const assistantInteractive = interactiveAssistantResult || conversationOpen;
  const { t, i18n } = useTranslation();

  const updatePhase = useCallback((nextPhase: Phase) => {
    if (nextPhase !== "result") setPolishFlash(false);
    phaseRef.current = nextPhase;
    setPhase(nextPhase);
  }, []);
  const acceptsWaveformSample = useCallback((sid: number) =>
    sid === latestSessionIdRef.current && sid !== terminalSessionIdRef.current && (phaseRef.current === "starting" || phaseRef.current === "recording"), []);

  const resetConversationState = useCallback(() => {
    conversationOpenRef.current = false;
    conversationRequestGenerationRef.current += 1;
    assistantRetryGenerationRef.current += 1;
    conversationShouldAutoScrollRef.current = true;
    void cancelAssistantConversation().catch(() => undefined);
    setAssistantRequest(""); setAssistantSources([]); setAssistantGoogleSearchEntryPoint(""); setAssistantSearchError(null);
    setAssistantSearchQuery(""); setAssistantSearchProvider(null); setAssistantSearchElapsedMs(null); setAssistantElapsedMs(null);
    setAssistantRetryBusy(false); setConversationOpen(false); setConversationMessages([]); setConversationInput("");
    setConversationBusy(false); setConversationDraft(""); setConversationError(null);
    conversationInitialResponseRef.current = ""; conversationDraftRef.current = "";
    conversationTurnSourcesRef.current = []; conversationTurnGoogleSearchEntryPointRef.current = "";
  }, []);

  const prepareLiveEvent = useCallback((sessionId: unknown, revision: unknown, allowEqualRevision = false) => {
    if (!isValidSessionId(sessionId) || (revision !== undefined && !isValidRevision(revision)) || sessionId < latestSessionIdRef.current) return null;
    const isNewSession = sessionId > latestSessionIdRef.current;
    if (isNewSession) {
      latestSessionIdRef.current = sessionId;
      finalTranscriptionSessionIdRef.current = 0;
      latestRevisionRef.current = -1;
      pairedOutcomeRevisionRef.current = null;
      terminalSessionIdRef.current = 0;
      setCapsuleSessionId(sessionId);
      apiWarningRef.current = null; setApiWarning(null);
      resetConversationState();
    }
    if (revision === undefined && !isNewSession && latestRevisionRef.current >= 0) return null;
    if (isValidRevision(revision) && (revision < latestRevisionRef.current || (revision === latestRevisionRef.current && !allowEqualRevision))) return null;
    return { sessionId, revision: isValidRevision(revision) ? revision : null, isNewSession };
  }, [resetConversationState]);

  const clearFadeTimer = useCallback(() => {
    if (fadeTimerRef.current) { clearTimeout(fadeTimerRef.current); fadeTimerRef.current = null; }
    if (cleanupTimerRef.current) { clearTimeout(cleanupTimerRef.current); cleanupTimerRef.current = null; }
  }, []);

  const scheduleResultFade = useCallback((delay: number) => {
    clearFadeTimer();
    const expected = latestSessionIdRef.current;
    fadeTimerRef.current = setTimeout(() => { if (latestSessionIdRef.current === expected) { setFadingOut(true); fadeTimerRef.current = null; } }, delay);
    cleanupTimerRef.current = setTimeout(() => {
      if (latestSessionIdRef.current !== expected) return;
      setText(""); setInterimSegments(null); setOutcome(null); apiWarningRef.current = null; setApiWarning(null);
      updatePhase("idle"); setFadingOut(false); setStreamTokens(0); cleanupTimerRef.current = null;
    }, delay + 400);
  }, [clearFadeTimer, updatePhase]);

  const showApiWarning = useCallback((message: unknown, sessionId?: number) => {
    if (typeof message !== "string" || !message.trim()) return;
    if (sessionId !== undefined && (!isValidSessionId(sessionId) || sessionId < latestSessionIdRef.current)) return;
    if (phaseRef.current === "idle") return;
    apiWarningRef.current = message; setApiWarning(message); setFadingOut(false);
    if (phaseRef.current === "result" || phaseRef.current === "outcome") scheduleResultFade(API_WARNING_FADE_DELAY_MS);
  }, [scheduleResultFade]);

  useTauriEvent<{ message: string; sessionId?: number }>("api-warning", (p) => showApiWarning(p.message, p.sessionId));

  useEffect(() => {
    const applyTheme = () => {
      const stored = readLocalStorage(THEME_STORAGE_KEY);
      document.documentElement.setAttribute(
        "data-theme",
        stored === "dark" || stored === "light" ? stored : (window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light"),
      );
    };
    applyTheme();
    const onStorage = (e: StorageEvent) => {
      if (e.key === THEME_STORAGE_KEY) applyTheme();
      if (e.key === LANGUAGE_STORAGE_KEY && e.newValue) void i18n.changeLanguage(e.newValue);
    };
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    window.addEventListener("storage", onStorage);
    mq.addEventListener("change", applyTheme);
    return () => { window.removeEventListener("storage", onStorage); mq.removeEventListener("change", applyTheme); };
  }, [i18n]);

  const applyRecordingState = useCallback((payload: RecordingState) => {
    const { sessionId, revision, phase: lifecyclePhase, isStarting, isRecording, isProcessing, mode: nextMode } = payload;
    const live = prepareLiveEvent(sessionId, revision);
    if (!live) return;
    setMode(nextMode ?? "dictation");
    if (isStarting || isRecording) {
      if (live.revision !== null) latestRevisionRef.current = live.revision;
      setCapsuleSessionId(live.sessionId); pairedOutcomeRevisionRef.current = null; terminalSessionIdRef.current = 0;
      clearFadeTimer(); setFadingOut(false); setText(""); setInterimSegments(null); setOutcome(null); setStreamTokens(0);
      setAssistantCopied(false); shouldAutoScrollRef.current = true;
      updatePhase(isStarting ? "starting" : "recording");
      return;
    }
    if (isProcessing) {
      if (live.revision !== null) latestRevisionRef.current = live.revision;
      pairedOutcomeRevisionRef.current = null; clearFadeTimer(); setFadingOut(false); setOutcome(null); updatePhase("processing");
      return;
    }
    if (lifecyclePhase === "outcome" && live.revision !== null) {
      latestRevisionRef.current = live.revision; terminalSessionIdRef.current = live.sessionId;
      pairedOutcomeRevisionRef.current = { sessionId: live.sessionId, revision: live.revision };
      return;
    }
    if (lifecyclePhase === "idle" && live.revision !== null) { latestRevisionRef.current = live.revision; pairedOutcomeRevisionRef.current = null; }
    if (!live.isNewSession && phaseRef.current === "starting") {
      terminalSessionIdRef.current = live.sessionId; clearFadeTimer(); setFadingOut(true);
      const expected = live.sessionId;
      cleanupTimerRef.current = setTimeout(() => {
        if (latestSessionIdRef.current !== expected) return;
        setOutcome(null); updatePhase("idle"); cleanupTimerRef.current = null;
      }, QUICK_CANCEL_CLEANUP_DELAY_MS);
    }
  }, [clearFadeTimer, prepareLiveEvent, updatePhase]);

  const applyRecordingOutcome = useCallback((payload: RecordingOutcome) => {
    const { sessionId, revision, outcome: nextOutcome, mode: nextMode } = payload;
    if (!isRecordingOutcomeKind(nextOutcome)) return;
    const allowPaired = isValidSessionId(sessionId) && isValidRevision(revision)
      && pairedOutcomeRevisionRef.current?.sessionId === sessionId && pairedOutcomeRevisionRef.current.revision === revision;
    const live = prepareLiveEvent(sessionId, revision, allowPaired);
    if (!live) return;
    if (live.revision !== null) latestRevisionRef.current = live.revision;
    pairedOutcomeRevisionRef.current = null; terminalSessionIdRef.current = live.sessionId;
    clearFadeTimer(); setMode(nextMode ?? "dictation");
    setText((cur) => (!live.isNewSession && nextMode === "assistant" && nextOutcome === "processing_error" ? cur : ""));
    setInterimSegments(null); setStreamTokens(0); setAssistantCopied(false); setOutcome(nextOutcome);
    updatePhase("outcome"); setFadingOut(false);
    const expected = live.sessionId;
    const fadeDelay = apiWarningRef.current ? API_WARNING_FADE_DELAY_MS : OUTCOME_FADE_DELAY_MS;
    fadeTimerRef.current = setTimeout(() => { if (latestSessionIdRef.current === expected) { setFadingOut(true); fadeTimerRef.current = null; } }, fadeDelay);
    cleanupTimerRef.current = setTimeout(() => {
      if (latestSessionIdRef.current !== expected) return;
      setText(""); setOutcome(null); updatePhase("idle"); cleanupTimerRef.current = null;
    }, apiWarningRef.current ? API_WARNING_FADE_DELAY_MS + 400 : OUTCOME_CLEANUP_DELAY_MS);
  }, [clearFadeTimer, prepareLiveEvent, updatePhase]);

  const hydrateRecordingSnapshot = useCallback((snapshot: RecordingSnapshot | null) => {
    if (!snapshot || !isValidSessionId(snapshot.sessionId) || !isValidRevision(snapshot.revision) || snapshot.sessionId <= latestSessionIdRef.current) return;
    if (snapshot.phase === "idle") {
      latestSessionIdRef.current = snapshot.sessionId; latestRevisionRef.current = snapshot.revision; terminalSessionIdRef.current = snapshot.sessionId;
      clearFadeTimer(); setMode(snapshot.mode); setText(""); setInterimSegments(null); setOutcome(null); setStreamTokens(0);
      setAssistantCopied(false); setFadingOut(true); updatePhase("idle");
      return;
    }
    if (snapshot.phase === "outcome") {
      if (isRecordingOutcomeKind(snapshot.outcome)) {
        applyRecordingOutcome({ sessionId: snapshot.sessionId, revision: snapshot.revision, mode: snapshot.mode, outcome: snapshot.outcome, detail: snapshot.detail });
      }
      return;
    }
    applyRecordingState({
      sessionId: snapshot.sessionId, revision: snapshot.revision, mode: snapshot.mode,
      isStarting: snapshot.phase === "starting", isRecording: snapshot.phase === "recording", isProcessing: snapshot.phase === "processing",
    });
  }, [applyRecordingOutcome, applyRecordingState, clearFadeTimer, updatePhase]);

  useEffect(() => {
    let disposed = false;
    let unlistenState: (() => void) | null = null;
    let unlistenOutcome: (() => void) | null = null;
    void (async () => {
      try {
        const [s, o] = await Promise.allSettled([
          listen<RecordingState>("recording-state", (e) => applyRecordingState(e.payload)),
          listen<RecordingOutcome>("recording-outcome", (e) => applyRecordingOutcome(e.payload)),
        ]);
        if (s.status !== "fulfilled" || o.status !== "fulfilled" || disposed) {
          if (s.status === "fulfilled") s.value();
          if (o.status === "fulfilled") o.value();
          return;
        }
        unlistenState = s.value; unlistenOutcome = o.value;
        try { const snap = await getRecordingSnapshot(); if (!disposed) hydrateRecordingSnapshot(snap); } catch { void 0; }
      } catch { void 0; }
    })();
    return () => { disposed = true; unlistenState?.(); unlistenOutcome?.(); clearFadeTimer(); };
  }, [applyRecordingOutcome, applyRecordingState, clearFadeTimer, hydrateRecordingSnapshot]);

  useTauriEvent<{ status: string; tokens?: number; sessionId?: number; error?: string; message?: string }>("ai-polish-status", (p) => {
    const { status, tokens, sessionId } = p;
    if ((typeof sessionId === "number" && sessionId < latestSessionIdRef.current) || sessionId === terminalSessionIdRef.current) return;
    if (status === "error") showApiWarning(p.error || p.message, sessionId);
    else if (status === "polishing" || status === "fallback") { clearFadeTimer(); setFadingOut(false); setStreamTokens(0); updatePhase("polishing"); }
    else if (status === "streaming" && typeof tokens === "number" && tokens > 0) setStreamTokens(tokens);
  });

  useTauriEvent<AssistantStreamEvent>("assistant-stream", (p) => {
    const { sessionId, chunk, status, request, source, sources, query, searchProvider, elapsedMs, searchElapsedMs, googleSearchEntryPoint, message } = p;
    if (sessionId === terminalSessionIdRef.current) return;
    if (typeof sessionId === "number") {
      if (sessionId < latestSessionIdRef.current) return;
      latestSessionIdRef.current = sessionId;
    }
    setMode("assistant");
    if (status === "started") {
      clearFadeTimer(); setFadingOut(false); setText(""); setInterimSegments(null); setOutcome(null); setAssistantCopied(false);
      setAssistantSearchError(null); setAssistantGoogleSearchEntryPoint(""); setAssistantSearchQuery("");
      setAssistantSearchElapsedMs(null); setAssistantElapsedMs(null);
      if (request?.trim()) setAssistantRequest(request.trim());
      if (searchProvider) setAssistantSearchProvider(searchProvider);
      shouldAutoScrollRef.current = true; updatePhase("polishing");
    } else if (status === "searching") {
      clearFadeTimer(); setFadingOut(false);
      if (query?.trim()) setAssistantSearchQuery(query.trim());
      if (searchProvider) setAssistantSearchProvider(searchProvider);
      updatePhase("searching");
    } else if (status === "search_complete" && Array.isArray(sources)) {
      setAssistantSources((cur) => mergeAssistantSources(cur, sources));
      if (typeof googleSearchEntryPoint === "string") setAssistantGoogleSearchEntryPoint(googleSearchEntryPoint);
      setAssistantSearchError(sources.length === 0 ? t("subtitle.conversation.searchNoResults") : null);
      if (query?.trim()) setAssistantSearchQuery(query.trim());
      if (searchProvider) setAssistantSearchProvider(searchProvider);
      if (typeof elapsedMs === "number") setAssistantSearchElapsedMs(elapsedMs);
    } else if (status === "citation" && source) {
      setAssistantSources((cur) => mergeAssistantSources(cur, [source]));
    } else if (status === "search_error") {
      setAssistantSearchError(t(searchNoticeKey(message)));
      if (query?.trim()) setAssistantSearchQuery(query.trim());
      if (searchProvider) setAssistantSearchProvider(searchProvider);
      if (typeof elapsedMs === "number") setAssistantSearchElapsedMs(elapsedMs);
    } else if (status === "done") {
      if (typeof elapsedMs === "number") setAssistantElapsedMs(elapsedMs);
      if (typeof searchElapsedMs === "number") setAssistantSearchElapsedMs(searchElapsedMs);
      if (searchProvider) setAssistantSearchProvider(searchProvider);
    } else if (chunk) {
      clearFadeTimer(); setFadingOut(false); updatePhase("polishing"); setText((prev) => prev + chunk);
    }
  });

  useTauriEvent<AssistantStreamEvent>("assistant-chat-stream", (p) => {
    const { sessionId, chunk, status, source, sources, message, googleSearchEntryPoint } = p;
    if (sessionId !== latestSessionIdRef.current || !conversationOpenRef.current) return;
    if (status === "started") {
      conversationDraftRef.current = ""; conversationTurnSourcesRef.current = []; conversationTurnGoogleSearchEntryPointRef.current = "";
      setConversationDraft(""); setConversationError(null);
    } else if (status === "searching") setConversationError(null);
    else if (status === "search_complete" && Array.isArray(sources)) {
      setConversationError(sources.length === 0 ? t("subtitle.conversation.searchNoResults") : null);
      conversationTurnSourcesRef.current = mergeAssistantSources(conversationTurnSourcesRef.current, sources);
      if (typeof googleSearchEntryPoint === "string") conversationTurnGoogleSearchEntryPointRef.current = googleSearchEntryPoint;
    } else if (status === "citation" && source) {
      conversationTurnSourcesRef.current = mergeAssistantSources(conversationTurnSourcesRef.current, [source]);
    } else if (status === "search_error") setConversationError(t(searchNoticeKey(message)));
    else if (status === "error") setConversationError(message || t("subtitle.conversation.sendFailed"));
    else if (chunk) { conversationDraftRef.current += chunk; setConversationDraft(conversationDraftRef.current); }
  }, () => setConversationError(t("subtitle.conversation.sendFailed")));

  useTauriEvent<TranscriptionResult>("transcription-result", (p) => {
    const { sessionId, interim } = p;
    if (sessionId === terminalSessionIdRef.current) return;
    if (typeof sessionId === "number") {
      if (sessionId < latestSessionIdRef.current) return;
      if (sessionId > latestSessionIdRef.current) { finalTranscriptionSessionIdRef.current = 0; apiWarningRef.current = null; setApiWarning(null); }
      if (interim && sessionId === finalTranscriptionSessionIdRef.current) return;
      latestSessionIdRef.current = sessionId;
    }
    setMode(p.mode ?? "dictation");
    const incomingText = p.text || "";
    setOutcome(null); setText(incomingText);
    if (interim) {
      const owner = latestSessionIdRef.current;
      const segments = validInterimSegments(p);
      setInterimSegments((prev) => {
        if (segments) return { ...segments, sessionId: owner };
        if (p.mode === "assistant") return null;
        const prevText = prev?.sessionId === owner ? prev.stableText + prev.tentativeText : "";
        if (prev?.legacy && prevText === incomingText) return prev;
        return { ...legacyInterimSegments(prevText, incomingText), sessionId: owner, legacy: true };
      });
      setFadingOut(false);
      return;
    }
    setInterimSegments(null);
    if (typeof sessionId === "number") finalTranscriptionSessionIdRef.current = sessionId;
    const finalText = incomingText.trim();
    clearFadeTimer();
    if (!finalText) { setText(""); updatePhase("processing"); setFadingOut(true); return; }
    setText(finalText); setPolishFlash(Boolean(p.polished)); updatePhase("result"); setFadingOut(false);
    if (p.mode === "assistant") conversationInitialResponseRef.current = finalText;
    else scheduleResultFade(apiWarningRef.current ? API_WARNING_FADE_DELAY_MS : RESULT_FADE_DELAY_MS);
  });

  useEffect(() => {
    if (!assistantPanelActive) { shouldAutoScrollRef.current = true; return; }
    const node = assistantTextRef.current;
    if (node && shouldAutoScrollRef.current) node.scrollTop = node.scrollHeight;
  }, [assistantPanelActive, smoothText]);
  useEffect(() => {
    if (!conversationOpen) return;
    const frame = window.requestAnimationFrame(() => conversationInputRef.current?.focus());
    return () => window.cancelAnimationFrame(frame);
  }, [conversationOpen]);
  useEffect(() => {
    if (!conversationOpen) return;
    const node = conversationListRef.current;
    if (node && conversationShouldAutoScrollRef.current) node.scrollTop = node.scrollHeight;
  }, [conversationDraft, conversationMessages, conversationOpen]);
  useEffect(() => {
    if (!conversationOpen || !conversationInputRef.current) return;
    const node = conversationInputRef.current;
    node.style.height = "auto";
    node.style.height = `${Math.min(96, Math.max(32, node.scrollHeight))}px`;
    node.style.overflowY = node.scrollHeight > 96 ? "auto" : "hidden";
  }, [conversationInput, conversationOpen]);
  useEffect(() => () => clearFadeTimer(), [clearFadeTimer]);

  const isAssistant = mode === "assistant";
  const isStreaming = isAssistant && !interimSegments && text.length > 0 && smoothText.length < text.length;
  const hasText = (isAssistant && !interimSegments ? smoothText : text).length > 0;
  useLayoutEffect(() => {
    if (!interimSegments?.legacy || !interimSegments.tentativeText || prefersReducedMotion()) return;
    const animation = tentativeRef.current?.animate?.([{ opacity: 0.64 }, { opacity: 1 }], { duration: 100, easing: "ease-out" });
    return () => animation?.cancel();
  }, [interimSegments]);

  const indicatorClass = phase === "processing" ? (isAssistant ? "subtitle-dot-assistant-processing" : "subtitle-dot-processing")
    : phase === "searching" ? "subtitle-dot-assistant"
    : phase === "polishing" ? (isAssistant ? "subtitle-dot-assistant" : "subtitle-dot-polishing") : null;
  const hintText = phase === "starting" ? t("subtitle.connectingMicrophone")
    : phase === "recording" ? t(isAssistant ? "subtitle.aiListening" : "subtitle.listening")
    : phase === "processing" ? t(isAssistant ? "subtitle.aiGenerating" : "subtitle.recognizing")
    : phase === "searching" ? t("subtitle.webSearching")
    : phase === "polishing" ? (isAssistant ? (hasText ? null : t("subtitle.aiGenerating"))
      : (streamTokens > 0 ? t("subtitle.polishingWithTokens", { tokens: streamTokens }) : t("subtitle.polishing"))) : null;
  const outcomeText = outcome ? t(`recording.outcome.${outcome}`) : null;

  const closeAssistantOverlay = useCallback(() => {
    clearFadeTimer(); setFadingOut(false); setText(""); setInterimSegments(null); setOutcome(null);
    setAssistantCopied(false); resetConversationState(); updatePhase("idle");
    void hideSubtitleWindow().catch(() => undefined);
  }, [clearFadeTimer, resetConversationState, updatePhase]);
  const handleAssistantCopy = useCallback((e: MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    if (text.trim()) void copyToClipboard(text).then(() => setAssistantCopied(true)).catch(() => undefined);
  }, [text]);
  const trackAutoScroll = (ref: React.MutableRefObject<boolean>) => (e: UIEvent<HTMLDivElement>) => {
    const n = e.currentTarget;
    ref.current = n.scrollHeight - n.clientHeight - n.scrollTop <= 24;
  };
  const handleOpenAssistantUrl = useCallback((url: string) => { void openAssistantSource(url).catch(() => undefined); }, []);
  const handleOpenConversation = useCallback((e: MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    const initial = conversationInitialResponseRef.current || text.trim();
    if (!assistantRequest.trim() || !initial) {
      setConversationError(t("subtitle.conversation.requestMissing"));
      conversationOpenRef.current = true; setConversationOpen(true);
      return;
    }
    clearFadeTimer(); conversationShouldAutoScrollRef.current = true; conversationInitialResponseRef.current = initial;
    if (conversationMessages.length === 0) {
      setConversationMessages([{ id: ++conversationMessageIdRef.current, role: "assistant", content: initial, sources: assistantSources, googleSearchEntryPoint: assistantGoogleSearchEntryPoint || undefined }]);
    }
    setConversationError(assistantSearchError); conversationOpenRef.current = true; setConversationOpen(true);
  }, [assistantRequest, assistantGoogleSearchEntryPoint, assistantSearchError, assistantSources, clearFadeTimer, conversationMessages.length, t, text]);
  const handleCloseConversation = useCallback((e: MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    conversationOpenRef.current = false; conversationRequestGenerationRef.current += 1;
    void cancelAssistantConversation().catch(() => undefined);
    setConversationOpen(false); setConversationInput(""); setConversationDraft(""); setConversationBusy(false); conversationDraftRef.current = "";
  }, []);

  const submitConversationMessage = useCallback(async () => {
    const message = conversationInput.trim();
    const initialResponse = conversationInitialResponseRef.current;
    if (!message || conversationBusy) return;
    if (!assistantRequest.trim() || !initialResponse) { setConversationError(t("subtitle.conversation.requestMissing")); return; }
    const priorHistory: AssistantConversationTurn[] = conversationMessages.slice(1).slice(-12).map(({ role, content }) => ({ role, content }));
    const sid = latestSessionIdRef.current;
    const gen = ++conversationRequestGenerationRef.current;
    const isCurrent = () => gen === conversationRequestGenerationRef.current && sid === latestSessionIdRef.current && conversationOpenRef.current;
    setConversationMessages((cur) => [...cur, { id: ++conversationMessageIdRef.current, role: "user", content: message }]);
    conversationShouldAutoScrollRef.current = true; setConversationInput(""); setConversationBusy(true);
    setConversationError(null); setConversationDraft(""); conversationDraftRef.current = ""; conversationTurnSourcesRef.current = [];
    try {
      const response = await continueAssistantConversation({ sessionId: sid, initialRequest: assistantRequest, initialResponse, history: priorHistory, message });
      if (!isCurrent()) return;
      setConversationMessages((cur) => [...cur, {
        id: ++conversationMessageIdRef.current, role: "assistant", content: response.trim(),
        sources: conversationTurnSourcesRef.current, googleSearchEntryPoint: conversationTurnGoogleSearchEntryPointRef.current || undefined,
      }]);
      setConversationDraft(""); conversationDraftRef.current = "";
    } catch (error) {
      if (isCurrent()) setConversationError(error instanceof Error && error.message.trim() ? error.message : t("subtitle.conversation.sendFailed"));
    } finally {
      if (gen === conversationRequestGenerationRef.current) setConversationBusy(false);
    }
  }, [assistantRequest, conversationBusy, conversationInput, conversationMessages, t]);

  const handleRetryAssistant = useCallback(async (e: MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    const request = assistantRequest.trim();
    const sid = latestSessionIdRef.current;
    if (!request || !isValidSessionId(sid) || assistantRetryBusy) return;
    const gen = ++assistantRetryGenerationRef.current;
    const isCurrent = () => sid === latestSessionIdRef.current && gen === assistantRetryGenerationRef.current;
    setAssistantRetryBusy(true); setAssistantSearchError(null); setAssistantSources([]); setAssistantSearchQuery("");
    setAssistantSearchElapsedMs(null); setAssistantElapsedMs(null); setText(""); updatePhase("polishing");
    try {
      const finalText = (await retryAssistantRequest({ sessionId: sid, request })).trim();
      if (!isCurrent()) return;
      setText(finalText); conversationInitialResponseRef.current = finalText; updatePhase(finalText ? "result" : "outcome");
    } catch {
      if (isCurrent()) { setAssistantSearchError(t("subtitle.conversation.searchFailed")); updatePhase("result"); }
    } finally { if (isCurrent()) setAssistantRetryBusy(false); }
  }, [assistantRequest, assistantRetryBusy, updatePhase, t]);

  const scrollRenderedAssistantContent = useCallback(() => {
    if (assistantTextRef.current && shouldAutoScrollRef.current) assistantTextRef.current.scrollTop = assistantTextRef.current.scrollHeight;
    if (conversationListRef.current && conversationShouldAutoScrollRef.current) conversationListRef.current.scrollTop = conversationListRef.current.scrollHeight;
  }, []);
  const renderAssistantContent = (content: string, streaming = false) => (
    <Suspense fallback={content}>
      <MarkdownContent content={content} streaming={streaming} onOpenLink={handleOpenAssistantUrl} onContentRendered={scrollRenderedAssistantContent} />
    </Suspense>
  );
  const renderSources = (sources?: AssistantSource[]) => !sources?.length ? null : (
    <div className="subtitle-source-list" aria-label={t("subtitle.conversation.sources")}>
      {sources.map((s, i) => (
        <button key={`${s.url}-${i}`} type="button" className="subtitle-source-link" title={s.url} onClick={(e) => { e.stopPropagation(); handleOpenAssistantUrl(s.url); }}>
          <span>{s.title || s.url}</span><ExternalLink size={11} aria-hidden="true" />
        </button>
      ))}
    </div>
  );

  return (
    <div className={`subtitle-root${assistantInteractive ? " subtitle-root-interactive" : ""}`} role="presentation" onClick={assistantInteractive ? closeAssistantOverlay : undefined}>
      <div
        key={capsuleSessionId}
        className={`subtitle-capsule${apiWarning ? " subtitle-capsule-warning" : ""}${fadingOut ? " subtitle-fade-out" : ""}${assistantPanelActive ? " subtitle-capsule-assistant" : ""}${assistantInteractive ? " subtitle-capsule-interactive" : ""}${conversationOpen ? " subtitle-capsule-conversation" : ""}`}
        role="presentation"
        onClick={assistantInteractive ? (e) => e.stopPropagation() : undefined}
      >
        {conversationOpen ? (
          <section className="subtitle-conversation" role="dialog" aria-label={t("subtitle.conversation.title")}>
            <header className="subtitle-conversation-header">
              <div className="subtitle-conversation-title"><MessageCircle size={15} aria-hidden="true" /><span>{t("subtitle.conversation.title")}</span></div>
              <button type="button" className="subtitle-conversation-close" onClick={handleCloseConversation} aria-label={t("subtitle.conversation.close")} title={t("subtitle.conversation.close")}><X size={15} aria-hidden="true" /></button>
            </header>
            <div ref={conversationListRef} className="subtitle-conversation-messages" aria-label={t("subtitle.conversation.history")} role="log" aria-live="polite" aria-busy={conversationBusy} tabIndex={0} onScroll={trackAutoScroll(conversationShouldAutoScrollRef)}>
              {conversationMessages.map((msg) => (
                <article key={msg.id} className={`subtitle-conversation-message is-${msg.role}`}>
                  <div className="subtitle-conversation-row">
                    {msg.role === "assistant" && <span className="subtitle-conversation-assistant-mark" aria-hidden="true"><MessageCircle size={12} /></span>}
                    <div className="subtitle-conversation-bubble">{msg.role === "assistant" ? renderAssistantContent(msg.content) : msg.content}</div>
                  </div>
                  {msg.role === "assistant" && renderSources(msg.sources)}
                  {msg.role === "assistant" && msg.googleSearchEntryPoint && <GoogleSearchEntryPoint html={msg.googleSearchEntryPoint} label="Google Search" onOpen={handleOpenAssistantUrl} />}
                </article>
              ))}
              {conversationBusy && (
                <article className="subtitle-conversation-message is-assistant is-streaming">
                  <div className="subtitle-conversation-row">
                    <span className="subtitle-conversation-assistant-mark" aria-hidden="true"><MessageCircle size={12} /></span>
                    <div className="subtitle-conversation-bubble">{conversationDraft ? renderAssistantContent(conversationDraft, true) : t("subtitle.conversation.thinking")}</div>
                  </div>
                </article>
              )}
            </div>
            {conversationError && <div className="subtitle-conversation-error" role="status">{conversationError}</div>}
            <form className="subtitle-conversation-composer" onSubmit={(e: FormEvent) => { e.preventDefault(); void submitConversationMessage(); }}>
              <textarea ref={conversationInputRef} value={conversationInput} onChange={(e) => setConversationInput(e.target.value)}
                onKeyDown={(e: KeyboardEvent<HTMLTextAreaElement>) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); void submitConversationMessage(); } }}
                placeholder={t("subtitle.conversation.placeholder")} aria-label={t("subtitle.conversation.placeholder")} rows={1} maxLength={6000} disabled={conversationBusy || !assistantRequest.trim()} />
              <button type="submit" className="subtitle-conversation-send" disabled={conversationBusy || !assistantRequest.trim() || !conversationInput.trim()} aria-label={t("subtitle.conversation.send")} title={t("subtitle.conversation.send")}>
                <Send size={15} aria-hidden="true" />
              </button>
            </form>
          </section>
        ) : (
          <>
            {interactiveAssistantResult && (
              <div className="subtitle-assistant-actions">
                <span className={`subtitle-copy-status${assistantCopied ? " is-visible" : ""}`}>{t("common.copied")}</span>
                <button type="button" className="subtitle-action-button is-ready" onClick={handleAssistantCopy} tabIndex={0} aria-label={t("common.copy")} title={t("common.copy")}>
                  <Copy size={13} aria-hidden="true" /><span>{t("common.copy")}</span>
                </button>
                <button type="button" className="subtitle-action-button is-conversation is-ready" onClick={handleOpenConversation} tabIndex={0} aria-label={t("subtitle.conversation.open")} title={t("subtitle.conversation.open")}>
                  <MessageCircle size={13} aria-hidden="true" /><span>{t("subtitle.conversation.open")}</span>
                </button>
              </div>
            )}
            {(hasText || phase === "starting" || phase === "recording" || indicatorClass) && (
              <span className="subtitle-status-indicator" data-visible={phase === "starting" || phase === "recording" || !!indicatorClass} aria-hidden="true">
                {(phase === "starting" || phase === "recording") ? <SubtitleWaveform sessionId={capsuleSessionId} assistant={isAssistant} acceptsSample={acceptsWaveformSample} />
                  : indicatorClass ? <span className={indicatorClass} /> : null}
              </span>
            )}
            {hasText && (
              <div ref={assistantTextRef} className={`subtitle-text${isStreaming ? " subtitle-text-streaming" : ""}${polishFlash ? " subtitle-polish-flash" : ""}`}
                onAnimationEnd={(e) => { if (e.target === e.currentTarget) setPolishFlash(false); }} role="status" aria-live="polite"
                onScroll={assistantPanelActive ? trackAutoScroll(shouldAutoScrollRef) : undefined}>
                {interimSegments ? (
                  <>
                    <span className="subtitle-interim-stable">{interimSegments.stableText}</span>
                    <span className="subtitle-interim-tentative" ref={tentativeRef}>{interimSegments.tentativeText}</span>
                  </>
                ) : assistantPanelActive ? renderAssistantContent(phase === "result" ? text : smoothText, phase !== "result")
                  : isAssistant ? smoothText : text}
              </div>
            )}
            {isAssistant && phase === "result" && renderSources(assistantSources)}
            {isAssistant && phase === "result" && assistantGoogleSearchEntryPoint && <GoogleSearchEntryPoint html={assistantGoogleSearchEntryPoint} label="Google Search" onOpen={handleOpenAssistantUrl} />}
            {isAssistant && phase === "result" && (assistantSearchQuery || assistantElapsedMs !== null) && (
              <div className="subtitle-search-meta" role="status">
                {assistantSearchQuery && <span className="subtitle-search-query" title={assistantSearchQuery}>{assistantSearchQuery}</span>}
                {assistantSearchProvider && <span>{t("subtitle.conversation.searchProvider", { provider: assistantSearchProvider })}</span>}
                {assistantSearchElapsedMs !== null && <span>{t("subtitle.conversation.searchTiming", { ms: assistantSearchElapsedMs })}</span>}
                {assistantElapsedMs !== null && <span>{t("subtitle.conversation.totalTiming", { ms: assistantElapsedMs })}</span>}
              </div>
            )}
            {assistantSearchError && isAssistant && phase === "result" && (
              <div className="subtitle-search-warning" role="status">
                <span>{assistantSearchError}</span>
                <button type="button" onClick={handleRetryAssistant} disabled={assistantRetryBusy}>{t(assistantRetryBusy ? "subtitle.conversation.retrying" : "common.retry")}</button>
              </div>
            )}
            {hasText && phase === "polishing" && streamTokens > 0 && <span className="subtitle-stream-badge">{streamTokens}</span>}
            {outcomeText && <span key={outcome} className="subtitle-hint" role="status">{outcomeText}</span>}
            {!hasText && !outcomeText && hintText && <span key={phase} className="subtitle-hint">{hintText}</span>}
          </>
        )}
        {apiWarning && <div className="subtitle-api-warning" role="status">{apiWarning}</div>}
      </div>
    </div>
  );
}
