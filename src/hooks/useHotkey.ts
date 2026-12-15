import { listen } from "@tauri-apps/api/event";
import { useState, useEffect, useCallback, useRef } from "react";
import { getHotkeyDiagnostic, registerCustomHotkey } from "@/api/tauri";
import { DEFAULT_HOTKEY, HOTKEY_STORAGE_KEY } from "@/lib/constants";
import { formatHotkeyForDisplay, normalizeHotkey } from "@/lib/hotkey";
import { readLocalStorage, writeLocalStorage } from "@/lib/storage";
import type { HotkeyDiagnostic } from "@/types";

interface UseHotkeyReturn {
  hotkeyDisplay: string;
  setHotkey: (shortcut: string) => Promise<void>;
  error: string | null;
  diagnostic: HotkeyDiagnostic | null;
}

const readStoredHotkey = () => {
  const stored = readLocalStorage(HOTKEY_STORAGE_KEY);
  return stored ? normalizeHotkey(stored) : DEFAULT_HOTKEY;
};

export function useHotkey(): UseHotkeyReturn {
  const [error, setError] = useState<string | null>(null);
  const [hotkeyRaw, setHotkeyRaw] = useState<string>(readStoredHotkey);
  const [diagnostic, setDiagnostic] = useState<HotkeyDiagnostic | null>(null);
  const mountedRef = useRef(true);
  const hotkeyRef = useRef(hotkeyRaw);
  hotkeyRef.current = hotkeyRaw;

  const registerShortcut = useCallback(async (shortcut: string) => {
    const normalized = normalizeHotkey(shortcut);
    await registerCustomHotkey(normalized);
    if (!mountedRef.current) return normalized;
    setError(null);
    setHotkeyRaw(normalized);
    hotkeyRef.current = normalized;
    writeLocalStorage(HOTKEY_STORAGE_KEY, normalized);
    return normalized;
  }, []);

  const setHotkey = useCallback(async (shortcut: string) => {
    try { setError(null); await registerShortcut(shortcut); }
    catch (err) {
      if (mountedRef.current) setError(err instanceof Error ? err.message : String(err));
      throw err;
    }
  }, [registerShortcut]);

  useEffect(() => {
    mountedRef.current = true;
    void setHotkey(hotkeyRef.current || DEFAULT_HOTKEY).catch(() => {});
    return () => { mountedRef.current = false; };
  }, [setHotkey]);

  useEffect(() => {
    let disposed = false;
    let unlisten: null | (() => void) = null;
    void getHotkeyDiagnostic().then((payload) => { if (!disposed) setDiagnostic(payload); }).catch(() => undefined);
    void listen<HotkeyDiagnostic>("hotkey-diagnostic", (e) => { if (!disposed) setDiagnostic(e.payload); })
      .then((fn) => { if (disposed) fn(); else unlisten = fn; })
      .catch(() => {});
    return () => { disposed = true; unlisten?.(); };
  }, []);

  return { hotkeyDisplay: formatHotkeyForDisplay(hotkeyRaw), setHotkey, error, diagnostic };
}
