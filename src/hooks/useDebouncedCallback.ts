import { useCallback, useEffect, useMemo, useRef } from "react";

export function useDebouncedCallback<TArgs extends unknown[]>(
  callback: (...args: TArgs) => void | Promise<void>,
  delayMs: number,
  options?: { onUnmount?: "cancel" | "flush" },
) {
  const callbackRef = useRef(callback);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingArgsRef = useRef<TArgs | null>(null);
  const tailRef = useRef<Promise<void> | null>(null);
  callbackRef.current = callback;

  const cancel = useCallback(() => {
    if (timerRef.current !== null) { clearTimeout(timerRef.current); timerRef.current = null; }
    pendingArgsRef.current = null;
  }, []);

  const invoke = useCallback((args: TArgs): Promise<void> => {
    const fn = callbackRef.current;
    const run = (): Promise<void> => {
      try { return Promise.resolve(fn(...args)); }
      catch (error) { return Promise.reject(error); }
    };
    const running = tailRef.current === null ? run() : tailRef.current.then(run, run);
    tailRef.current = running;
    const clear = () => { if (tailRef.current === running) tailRef.current = null; };
    void running.then(clear, clear);
    return running;
  }, []);

  const flush = useCallback(async () => {
    if (timerRef.current === null || pendingArgsRef.current === null) { await tailRef.current; return; }
    const args = pendingArgsRef.current;
    clearTimeout(timerRef.current);
    timerRef.current = null;
    pendingArgsRef.current = null;
    await invoke(args);
  }, [invoke]);

  const schedule = useCallback((...args: TArgs) => {
    cancel();
    pendingArgsRef.current = args;
    timerRef.current = setTimeout(() => {
      const pending = pendingArgsRef.current;
      timerRef.current = null;
      pendingArgsRef.current = null;
      if (pending !== null) void invoke(pending).catch(() => undefined);
    }, delayMs);
  }, [cancel, delayMs, invoke]);

  useEffect(() => () => {
    if (options?.onUnmount === "flush") void flush().catch(() => undefined);
    else cancel();
  }, [cancel, flush, options?.onUnmount]);

  return useMemo(() => ({ schedule, cancel, flush }), [schedule, cancel, flush]);
}
