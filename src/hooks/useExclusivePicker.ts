import { useState, useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { prefersReducedMotion } from "@/lib/motion";

const POPOVER_EXIT_MS = 160;

export function useExclusivePicker<T extends string>() {
  const [active, setActive] = useState<T | null>(null);
  const [closing, setClosing] = useState<T | null>(null);
  const activeRef = useRef<T | null>(null);
  const refs = useRef(new Map<T, HTMLDivElement | null>());
  const closingTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const typeaheadTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const typeaheadBuffer = useRef("");
  activeRef.current = active;

  const scheduleClose = useCallback((id: T) => {
    setClosing(prefersReducedMotion() ? null : id);
    clearTimeout(closingTimer.current);
    closingTimer.current = setTimeout(() => setClosing(null), POPOVER_EXIT_MS);
  }, []);

  const isOpen = useCallback((id: T) => active === id || closing === id, [active, closing]);
  const isExpanded = useCallback((id: T) => active === id, [active]);

  const toggle = useCallback((id: T) => {
    setActive((prev) => {
      if (prev === id) { scheduleClose(id); return null; }
      clearTimeout(closingTimer.current);
      setClosing(null);
      return id;
    });
  }, [scheduleClose]);

  const close = useCallback(() => {
    const closingId = activeRef.current;
    if (!closingId) return;
    setActive(null);
    scheduleClose(closingId);
    window.requestAnimationFrame(() => {
      refs.current.get(closingId)?.querySelector<HTMLElement>("[aria-haspopup]")?.focus({ preventScroll: true });
    });
  }, [scheduleClose]);

  const popoverClass = useCallback(
    (id: T) => (closing === id ? "picker-popover picker-popover-exit" : "picker-popover"),
    [closing],
  );
  const setRef = useCallback((id: T) => (el: HTMLDivElement | null) => { refs.current.set(id, el); }, []);

  useEffect(() => {
    if (!active) return;
    const onPointerDown = (e: PointerEvent) => {
      const ref = refs.current.get(active);
      if (ref && !ref.contains(e.target as Node)) { setActive(null); scheduleClose(active); }
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [active, scheduleClose]);

  useLayoutEffect(() => {
    if (!active) return;
    const container = refs.current.get(active);
    const trigger = container?.querySelector<HTMLElement>("[aria-haspopup]");
    const listbox = container?.querySelector<HTMLElement>('[role="listbox"], [role="dialog"]');
    if (!container || !trigger || !listbox) return;

    const isDialog = listbox.getAttribute("role") === "dialog";
    const listboxId = `picker-${String(active)}-${isDialog ? "dialog" : "listbox"}`;
    listbox.id = listboxId;
    trigger.setAttribute("aria-controls", listboxId);
    if (!listbox.hasAttribute("aria-label")) {
      const triggerLabel = trigger.getAttribute("aria-label");
      if (triggerLabel) listbox.setAttribute("aria-label", triggerLabel);
    }

    const popover = listbox.closest<HTMLElement>(".picker-popover");
    if (popover) {
      const containerRect = container.getBoundingClientRect();
      const boundaryRect = container.closest<HTMLElement>(".settings-content")?.getBoundingClientRect();
      const availableBelow = (boundaryRect?.bottom ?? window.innerHeight) - containerRect.bottom;
      const availableAbove = containerRect.top - (boundaryRect?.top ?? 0);
      const desiredHeight = Math.min(popover.scrollHeight || 280, 280);
      popover.dataset.placement = availableBelow < desiredHeight && availableAbove > availableBelow ? "top" : "bottom";
    }

    if (isDialog) {
      const onEscape = (event: globalThis.KeyboardEvent) => {
        if (event.key === "Escape") { event.preventDefault(); close(); }
      };
      container.addEventListener("keydown", onEscape);
      const frame = window.requestAnimationFrame(() => {
        (listbox.querySelector<HTMLElement>('[aria-pressed="true"]:not(:disabled)')
          ?? listbox.querySelector<HTMLElement>("button:not(:disabled)"))?.focus({ preventScroll: true });
      });
      return () => {
        window.cancelAnimationFrame(frame);
        container.removeEventListener("keydown", onEscape);
        trigger.removeAttribute("aria-controls");
      };
    }

    let options: HTMLButtonElement[] = [];
    const updateOptions = () => {
      options = Array.from(listbox.querySelectorAll<HTMLButtonElement>("button.picker-option:not(:disabled)"));
      const focused = options.find((o) => o === document.activeElement);
      options.forEach((o, i) => {
        o.id = `${listboxId}-option-${i}`;
        o.setAttribute("role", "option");
        o.setAttribute("aria-selected", String(o.dataset.active === "true"));
        o.tabIndex = focused ? (o === focused ? 0 : -1) : (o.dataset.active === "true" ? 0 : -1);
      });
      if (options.length && !options.some((o) => o.tabIndex === 0)) options[0].tabIndex = 0;
    };
    updateOptions();

    const observer = new MutationObserver(updateOptions);
    observer.observe(listbox, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-active", "disabled"] });

    let openingFocusFrame: number | undefined;
    const focusOption = (index: number) => {
      if (openingFocusFrame !== undefined) { window.cancelAnimationFrame(openingFocusFrame); openingFocusFrame = undefined; }
      if (!options.length) return;
      const normalized = (index + options.length) % options.length;
      options.forEach((o, i) => { o.tabIndex = i === normalized ? 0 : -1; });
      const option = options[normalized];
      option.focus({ preventScroll: true });
      const optionRect = option.getBoundingClientRect();
      const listRect = listbox.getBoundingClientRect();
      if (optionRect.top < listRect.top) listbox.scrollTop -= listRect.top - optionRect.top;
      else if (optionRect.bottom > listRect.bottom) listbox.scrollTop += optionRect.bottom - listRect.bottom;
    };

    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.target instanceof Element && event.target.closest("select")) return;
      if (event.key === "Escape") { event.preventDefault(); close(); return; }
      if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement) return;
      updateOptions();
      const cur = options.findIndex((o) => o === document.activeElement);
      const navTarget: Record<string, number> = {
        ArrowDown: cur < 0 ? 0 : cur + 1,
        ArrowUp: cur < 0 ? options.length - 1 : cur - 1,
        Home: 0,
        End: options.length - 1,
      };
      if (event.key in navTarget) { event.preventDefault(); focusOption(navTarget[event.key]); return; }
      if (event.key.length === 1 && !event.altKey && !event.ctrlKey && !event.metaKey) {
        typeaheadBuffer.current += event.key.toLocaleLowerCase();
        clearTimeout(typeaheadTimer.current);
        typeaheadTimer.current = setTimeout(() => { typeaheadBuffer.current = ""; }, 500);
        const match = options.findIndex((o) => o.textContent?.trim().toLocaleLowerCase().startsWith(typeaheadBuffer.current));
        if (match >= 0) { event.preventDefault(); focusOption(match); }
      }
    };

    container.addEventListener("keydown", onKeyDown);
    if (!container.querySelector("input, textarea")) {
      openingFocusFrame = window.requestAnimationFrame(() => {
        openingFocusFrame = undefined;
        const selected = options.findIndex((o) => o.dataset.active === "true");
        focusOption(selected >= 0 ? selected : 0);
      });
    }
    return () => {
      if (openingFocusFrame !== undefined) window.cancelAnimationFrame(openingFocusFrame);
      container.removeEventListener("keydown", onKeyDown);
      observer.disconnect();
      trigger.removeAttribute("aria-controls");
    };
  }, [active, close]);

  useEffect(() => () => { clearTimeout(closingTimer.current); clearTimeout(typeaheadTimer.current); }, []);

  return { active, isOpen, isExpanded, toggle, close, setRef, popoverClass };
}
