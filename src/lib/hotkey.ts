import { DEFAULT_HOTKEY } from "./constants";

export const HOTKEY_MODIFIER_ORDER = [
  "Ctrl", "LeftCtrl", "RightCtrl", "Alt", "LeftAlt", "RightAlt", "Shift", "Super",
] as const;

export type HotkeyModifier = (typeof HOTKEY_MODIFIER_ORDER)[number];

const NAMED_KEY_ALIASES: Record<string, string> = {
  escape: "Escape", esc: "Escape", enter: "Enter", tab: "Tab", " ": "Space", space: "Space",
  backspace: "Backspace", delete: "Delete", insert: "Insert", home: "Home", end: "End",
  pageup: "PageUp", pagedown: "PageDown", arrowup: "ArrowUp", up: "ArrowUp",
  arrowdown: "ArrowDown", down: "ArrowDown", arrowleft: "ArrowLeft", left: "ArrowLeft",
  arrowright: "ArrowRight", right: "ArrowRight", capslock: "CapsLock", "caps lock": "CapsLock",
};

const MODIFIER_ALIASES: Record<string, HotkeyModifier> = {
  ctrl: "Ctrl", control: "Ctrl",
  leftctrl: "LeftCtrl", ctrlleft: "LeftCtrl", leftcontrol: "LeftCtrl", controlleft: "LeftCtrl",
  rightctrl: "RightCtrl", ctrlright: "RightCtrl", rightcontrol: "RightCtrl", controlright: "RightCtrl",
  alt: "Alt", option: "Alt", altgraph: "Alt",
  leftalt: "LeftAlt", altleft: "LeftAlt", leftoption: "LeftAlt",
  rightalt: "RightAlt", altright: "RightAlt", rightoption: "RightAlt",
  shift: "Shift",
  meta: "Super", super: "Super", win: "Super", cmd: "Super", command: "Super", os: "Super", windows: "Super",
};

const MODIFIER_DISPLAY: Partial<Record<HotkeyModifier, string>> = {
  LeftCtrl: "Left Ctrl", RightCtrl: "Right Ctrl", LeftAlt: "Left Alt", RightAlt: "Right Alt", Super: "Win",
};

const normalizeMainKeyToken = (token: string): string => {
  const v = token.trim();
  if (!v) return "";
  if (/^[a-z]$/i.test(v) || /^f([1-9]|1\d|2[0-4])$/i.test(v)) return v.toUpperCase();
  if (/^\d$/.test(v)) return v;
  return NAMED_KEY_ALIASES[v.toLowerCase()] ?? "";
};

export function formatHotkeyForDisplay(shortcut: string): string {
  return shortcut.split("+").map((t) => MODIFIER_DISPLAY[t.trim() as HotkeyModifier] ?? t.trim()).join("+");
}

export function normalizeHotkey(raw: string, fallback = DEFAULT_HOTKEY): string {
  const parts = raw.split("+").map((p) => p.trim()).filter(Boolean);
  if (!parts.length) return fallback;
  const modifiers = new Set<HotkeyModifier>();
  let mainKey = "";
  for (const token of parts) {
    const mod = MODIFIER_ALIASES[token.toLowerCase()];
    if (mod) modifiers.add(mod);
    else mainKey = normalizeMainKeyToken(token);
  }
  const ordered = HOTKEY_MODIFIER_ORDER.filter((k) => modifiers.has(k));
  if (!mainKey) return ordered.length ? ordered.join("+") : fallback;
  return [...ordered, mainKey].join("+");
}

export function modifierFromKeyboardEvent(event: KeyboardEvent): HotkeyModifier | null {
  const key = event.key.toLowerCase();
  const code = event.code.toLowerCase();
  if (code === "controlleft") return "LeftCtrl";
  if (code === "controlright") return "RightCtrl";
  if (key === "control") return "Ctrl";
  if (code === "altleft") return "LeftAlt";
  if (code === "altright") return "RightAlt";
  if (key === "alt" || key === "altgraph") return "Alt";
  if (key === "shift" || code === "shiftleft" || code === "shiftright") return "Shift";
  if (key === "meta" || key === "os" || key === "win" || code === "metaleft" || code === "metaright") return "Super";
  return null;
}

function collectModifiers(event: KeyboardEvent, active: Set<HotkeyModifier>): Set<HotkeyModifier> {
  const modifiers = new Set<HotkeyModifier>(active);
  const hasPhysicalCtrl = active.has("LeftCtrl") || active.has("RightCtrl");
  const hasPhysicalAlt = active.has("LeftAlt") || active.has("RightAlt");
  const altGraphActive = active.has("RightAlt") && event.getModifierState("AltGraph");
  if (!hasPhysicalCtrl && !altGraphActive && (event.ctrlKey || event.getModifierState("Control"))) modifiers.add("Ctrl");
  if (!hasPhysicalAlt && (event.altKey || event.getModifierState("Alt") || event.getModifierState("AltGraph"))) modifiers.add("Alt");
  if (event.shiftKey || event.getModifierState("Shift")) modifiers.add("Shift");
  if (event.metaKey || event.getModifierState("Meta") || event.getModifierState("OS")) modifiers.add("Super");
  return modifiers;
}

function eventMainKey(event: KeyboardEvent): string {
  if (/^Key[A-Z]$/.test(event.code)) return event.code.slice(3);
  if (/^Digit[0-9]$/.test(event.code)) return event.code.slice(5);
  if (/^F([1-9]|1\d|2[0-4])$/.test(event.key.toUpperCase())) return event.key.toUpperCase();
  return NAMED_KEY_ALIASES[event.key.toLowerCase()] ?? "";
}

export function keyboardEventToHotkey(event: KeyboardEvent, activeModifiers: Set<HotkeyModifier>): string | null {
  if (modifierFromKeyboardEvent(event)) return null;
  const mainKey = eventMainKey(event);
  if (!mainKey) return null;
  const modifiers = collectModifiers(event, activeModifiers);
  return [...HOTKEY_MODIFIER_ORDER.filter((m) => modifiers.has(m)), mainKey].join("+");
}
