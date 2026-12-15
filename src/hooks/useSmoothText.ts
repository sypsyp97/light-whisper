import { useEffect, useRef, useState } from "react";
import { prefersReducedMotion } from "@/lib/motion";

interface SmoothTextOptions { enabled?: boolean; charsPerFrame?: number; snapThreshold?: number; maxCatchup?: number; }
interface GraphemeSegmenter { segment(text: string): Iterable<{ segment: string }>; }

const DEFAULTS: Required<SmoothTextOptions> = { enabled: true, charsPerFrame: 2.5, snapThreshold: 240, maxCatchup: 5 };
let cachedSegmenter: GraphemeSegmenter | null | undefined;

function getGraphemeSegmenter(): GraphemeSegmenter | null {
  if (cachedSegmenter !== undefined) return cachedSegmenter;
  try {
    const Segmenter = (Intl as typeof Intl & { Segmenter?: new (locales?: string, options?: { granularity: "grapheme" }) => GraphemeSegmenter }).Segmenter;
    cachedSegmenter = Segmenter ? new Segmenter(undefined, { granularity: "grapheme" }) : null;
  } catch { cachedSegmenter = null; }
  return cachedSegmenter;
}

export function segmentGraphemes(text: string): string[] {
  if (!text) return [];
  const segmenter = getGraphemeSegmenter();
  return segmenter ? Array.from(segmenter.segment(text), ({ segment }) => segment) : Array.from(text);
}

export function useSmoothText(source: string, options: SmoothTextOptions = {}): string {
  const { enabled, charsPerFrame, snapThreshold, maxCatchup } = { ...DEFAULTS, ...options };
  const [display, setDisplay] = useState(source);
  const displayRef = useRef(source);
  const graphemesRef = useRef<string[]>([]);
  const drawnRef = useRef(0);
  const rafRef = useRef<number | null>(null);
  const lastTimeRef = useRef<number | null>(null);
  const fracRef = useRef(0);

  useEffect(() => { displayRef.current = display; }, [display]);

  useEffect(() => {
    const cur = displayRef.current;
    const stopRaf = () => {
      if (rafRef.current) cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
      lastTimeRef.current = null;
      fracRef.current = 0;
    };
    const snap = (graphemes: string[]) => {
      stopRaf();
      graphemesRef.current = graphemes;
      drawnRef.current = graphemes.length;
      displayRef.current = source;
      setDisplay(source);
    };

    if (!enabled || !source.startsWith(cur) || source.length < cur.length) { snap(segmentGraphemes(source)); return; }
    const nextGraphemes = segmentGraphemes(source);
    graphemesRef.current = nextGraphemes;
    if (source === cur) { drawnRef.current = nextGraphemes.length; return; }
    if (drawnRef.current > nextGraphemes.length) drawnRef.current = nextGraphemes.length;

    const behind = nextGraphemes.length - drawnRef.current;
    if (behind <= 0) {
      const expected = nextGraphemes.slice(0, drawnRef.current).join("");
      if (expected !== cur) { displayRef.current = expected; setDisplay(expected); }
      return;
    }
    if (behind > snapThreshold || prefersReducedMotion()) { snap(nextGraphemes); return; }
    if (rafRef.current !== null) return;

    const tick = (time: number) => {
      const dt = Math.min(64, time - (lastTimeRef.current ?? time));
      lastTimeRef.current = time;
      const graphemes = graphemesRef.current;
      const total = graphemes.length;
      if (drawnRef.current >= total) { stopRaf(); return; }
      const catchup = Math.min(1 + (total - drawnRef.current) / 80, maxCatchup);
      fracRef.current += charsPerFrame * (dt / 16.6667) * catchup;
      const take = Math.floor(fracRef.current);
      if (take > 0) {
        fracRef.current -= take;
        drawnRef.current = Math.min(total, drawnRef.current + take);
        const next = graphemes.slice(0, drawnRef.current).join("");
        displayRef.current = next;
        setDisplay(next);
      }
      rafRef.current = requestAnimationFrame(tick);
    };
    rafRef.current = requestAnimationFrame(tick);
  }, [source, enabled, charsPerFrame, snapThreshold, maxCatchup]);

  useEffect(() => () => { if (rafRef.current) cancelAnimationFrame(rafRef.current); }, []);
  return enabled ? display : source;
}
