import { useEffect, useRef } from "react";

const BLOCKED_ELEMENTS = "script,iframe,object,embed,form,input,button,textarea,meta,link,base";

export function sanitizeGoogleSearchEntryPointHtml(html: string): string {
  if (!html.trim() || html.length > 64_000) return "";
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll(BLOCKED_ELEMENTS).forEach((el) => el.remove());
  doc.querySelectorAll("*").forEach((el) => {
    for (const attr of Array.from(el.attributes)) {
      const name = attr.name.toLowerCase();
      if (name.startsWith("on") || name === "srcdoc") el.removeAttribute(attr.name);
    }
    if (el instanceof HTMLAnchorElement) {
      try { if (new URL(el.href).protocol !== "https:") el.removeAttribute("href"); }
      catch { el.removeAttribute("href"); }
      el.removeAttribute("target");
    }
  });
  return `${Array.from(doc.head.querySelectorAll("style"), (s) => s.outerHTML).join("")}${doc.body.innerHTML}`;
}

export default function GoogleSearchEntryPoint({ html, label, onOpen }: { html: string; label: string; onOpen(url: string): void }) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const root = host.shadowRoot ?? host.attachShadow({ mode: "open" });
    root.innerHTML = sanitizeGoogleSearchEntryPointHtml(html);
    const handleClick = (event: Event) => {
      const anchor = event.composedPath().find((n): n is HTMLAnchorElement => n instanceof HTMLAnchorElement);
      if (!anchor?.href) return;
      event.preventDefault();
      event.stopPropagation();
      onOpen(anchor.href);
    };
    root.addEventListener("click", handleClick);
    return () => root.removeEventListener("click", handleClick);
  }, [html, onOpen]);
  return <div ref={hostRef} className="subtitle-google-search-entry" aria-label={label} />;
}
