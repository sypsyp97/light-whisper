import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import rehypeKatex from "rehype-katex";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import "katex/dist/katex.min.css";
import "@/styles/markdown.css";

interface MarkdownContentProps {
  content: string;
  streaming?: boolean;
  className?: string;
  onOpenLink?: (url: string) => void;
  onContentRendered?: () => void;
}

const BARE_DISPLAY_COMMAND = /^\\(?:d?frac|tfrac|sqrt|i{1,3}nt|oint|lim|max|min|operatorname|prod|sum)\b/;
const CJK_TEXT = /[\u3400-\u9fff]/;
const ALIGNAT_ENVIRONMENT = /\\begin\{alignat(\*?)\}\{\d+\}([\s\S]*?)\\end\{alignat\1\}/g;
const DISPLAY_ENVIRONMENT = /\\begin\{(equation\*?|displaymath|align\*?|flalign\*?|gather\*?|multline\*?)\}([\s\S]*?)\\end\{\1\}/g;
const DISPLAY_DOLLAR_MATH = /(?<!\\)\$\$([\s\S]*?)(?<!\\)\$\$/g;
const FENCED_CODE_SEGMENT = /(```[\s\S]*?```|~~~[\s\S]*?~~~)/g;
const MATH_SEGMENT = /(?<!\\)\$\$[\s\S]*?(?<!\\)\$\$|(?<!\\)\$(?!\$)[^\n]*?(?<!\\)\$(?!\$)/g;
const placeholder = (i: number) => `LIGHTWHISPERPROTECTEDSEGMENT${i}END`;

function mapOutsideCode(content: string, transform: (s: string) => string): string {
  return content.split(FENCED_CODE_SEGMENT).map((segment, i) => {
    if (i % 2 === 1) return segment;
    const spans: string[] = [];
    const safe = segment.replace(/`+[^`\n]*`+/g, (code) => { spans.push(code); return `LIGHTWHISPERCODESPAN${spans.length - 1}END`; });
    return spans.reduce((text, code, idx) => text.replace(`LIGHTWHISPERCODESPAN${idx}END`, () => code), transform(safe));
  }).join("");
}

function replaceLeafCommands(content: string, commands: string, replacement: (body: string) => string): string {
  const re = new RegExp(`\\\\(?:${commands})\\*?\\{([^{}]*)\\}`, "g");
  let cur = content;
  for (let d = 0; d < 8; d += 1) {
    let changed = false;
    cur = cur.replace(re, (_, body: string) => { changed = true; return replacement(body); });
    if (!changed) break;
  }
  return cur;
}

function humanizeLatexKey(value: string): string {
  const trimmed = value.trim();
  const year = trimmed.match(/(?:19|20)\d{2}/);
  const name = (year?.index === undefined ? trimmed : trimmed.slice(0, year.index))
    .replace(/(?:et[_-]?al)$/i, "").replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[_:.-]+/g, " ").trim()
    .replace(/\b\w/g, (c) => c.toUpperCase());
  return name && year ? `${name} ${year[0]}` : trimmed.replace(/[_:.-]+/g, " ").trim() || value;
}
const humanizeRef = (v: string) => v.trim().replace(/^[a-z]+:/i, "").replace(/[_-]+/g, " ").trim() || v;
const citationAuthor = (v: string) => humanizeLatexKey(v).replace(/\s+(?:19|20)\d{2}$/, "");
const citationYear = (v: string) => v.match(/(?:19|20)\d{2}/)?.[0] ?? humanizeLatexKey(v);

function normalizeLatexTextCommands(content: string): string {
  let out = content
    .replace(/~?\\citeyear\*?(?:\[[^\]]*\]){0,2}\{([^{}]+)\}/g, (_, k: string) => ` ${k.split(",").map(citationYear).join("; ")}`)
    .replace(/~?\\citeauthor\*?(?:\[[^\]]*\]){0,2}\{([^{}]+)\}/g, (_, k: string) => ` ${k.split(",").map(citationAuthor).join("; ")}`)
    .replace(/~?\\citet\*?(?:\[[^\]]*\]){0,2}\{([^{}]+)\}/g, (_, k: string) => ` ${k.split(",").map((key) => {
      const year = key.match(/(?:19|20)\d{2}/)?.[0];
      return year ? `${citationAuthor(key)} (${year})` : humanizeLatexKey(key);
    }).join("; ")}`)
    .replace(/~?\\citealp\*?(?:\[[^\]]*\]){0,2}\{([^{}]+)\}/g, (_, k: string) => ` ${k.split(",").map(humanizeLatexKey).join("; ")}`)
    .replace(/~?\\(?:cite|citep)\*?(?:\[[^\]]*\]){0,2}\{([^{}]+)\}/g, (_, k: string) => {
      const c = k.split(",").map(humanizeLatexKey).filter(Boolean);
      return c.length ? ` [${c.join("; ")}]` : "";
    })
    .replace(/~?\\eqref\{([^{}]+)\}/g, (_, l: string) => ` (${humanizeRef(l)})`)
    .replace(/~?\\(?:ref|autoref|cref|Cref)\{([^{}]+)\}/g, (_, l: string) => ` ${humanizeRef(l)}`)
    .replace(/\\label\{[^{}]*\}/g, "")
    .replace(/\\(?:section|chapter)\*?\{([^{}]+)\}/g, "\n## $1\n")
    .replace(/\\subsection\*?\{([^{}]+)\}/g, "\n### $1\n")
    .replace(/\\subsubsection\*?\{([^{}]+)\}/g, "\n#### $1\n")
    .replace(/\\paragraph\*?\{([^{}]+)\}/g, "\n**$1** ");
  for (let d = 0; d < 8; d += 1) {
    const prev = out;
    out = replaceLeafCommands(out, "emph|textit", (b) => `*${b}*`);
    out = replaceLeafCommands(out, "textbf", (b) => `**${b}**`);
    out = replaceLeafCommands(out, "texttt", (b) => `\`${b.replace(/`/g, "\\`")}\``);
    out = replaceLeafCommands(out, "underline|mbox|text", (b) => b);
    if (out === prev) break;
  }
  return out.replace(/\\([%&#_{}])/g, "$1");
}

function normalizeDisplayEnvironments(content: string): string {
  return content
    .replace(ALIGNAT_ENVIRONMENT, (_, _s: string, b: string) => `\n$$\n\\begin{aligned}\n${b.replace(/\\label\{[^{}]*\}/g, "").trim()}\n\\end{aligned}\n$$\n`)
    .replace(DISPLAY_ENVIRONMENT, (_, env: string, b: string) => {
      const clean = b.replace(/\\label\{[^{}]*\}/g, "").trim();
      const base = env.replace(/\*$/, "");
      const math = ["align", "alignat", "flalign", "multline"].includes(base) ? `\\begin{aligned}\n${clean}\n\\end{aligned}`
        : base === "gather" ? `\\begin{gathered}\n${clean}\n\\end{gathered}` : clean;
      return `\n$$\n${math}\n$$\n`;
    });
}

function isEscapedAt(content: string, index: number): boolean {
  let n = 0;
  for (let i = index - 1; i >= 0 && content[i] === "\\"; i -= 1) n += 1;
  return n % 2 === 1;
}
function isSingleDollarAt(s: string, i: number) {
  return s[i] === "$" && !isEscapedAt(s, i) && s[i - 1] !== "$" && s[i + 1] !== "$";
}
function nextSingleDollar(s: string, start: number): number {
  for (let i = start; i < s.length; i += 1) if (isSingleDollarAt(s, i)) return i;
  return -1;
}
function isLikelyCurrencyOpening(s: string, i: number): boolean {
  if (!/\d/.test(s[i + 1] ?? "")) return false;
  const close = nextSingleDollar(s, i + 1);
  if (close < 0) return true;
  const body = s.slice(i + 1, close);
  const after = s[close + 1] ?? "";
  return /\s$/.test(body) || (Boolean(after) && !/[\s,.;:!?，。：；！？)\]}]/.test(after) && /[,.;:?，。：；！？/\-–—]$/.test(body));
}

function protectMath(content: string): { text: string; segments: string[] } {
  const segments: string[] = [];
  let text = content.replace(DISPLAY_DOLLAR_MATH, (math, body: string, offset: number, source: string) => {
    const marker = placeholder(segments.length);
    const prefix = offset === 0 || source[offset - 1] === "\n" ? "" : "\n\n";
    const end = offset + math.length;
    const suffix = end === source.length || source[end] === "\n" ? "" : "\n\n";
    segments.push(`${prefix}$$\n${body.replace(/\\label\{[^{}]*\}/g, "").trim()}\n$$${suffix}`);
    return marker;
  });
  let escaped = "";
  for (let i = 0; i < text.length; i += 1) escaped += isSingleDollarAt(text, i) && isLikelyCurrencyOpening(text, i) ? "\\$" : text[i];
  text = escaped;
  let cursor = 0;
  let out = "";
  while (cursor < text.length) {
    const open = nextSingleDollar(text, cursor);
    if (open < 0) { out += text.slice(cursor); break; }
    const close = nextSingleDollar(text, open + 1);
    if (close < 0) { out += `${text.slice(cursor, open)}\\$${text.slice(open + 1)}`; break; }
    segments.push(`$${text.slice(open + 1, close).replace(/\\label\{[^{}]*\}/g, "")}$`);
    out += text.slice(cursor, open) + placeholder(segments.length - 1);
    cursor = close + 1;
  }
  return { text: out, segments };
}

function addFallbackMacroDefinitions(content: string): string {
  return mapOutsideCode(content, (seg) => seg.replace(MATH_SEGMENT, (math) => {
    const delim = math.startsWith("$$") ? "$$" : "$";
    const body = math.slice(delim.length, -delim.length);
    const defined = new Set<string>();
    for (const m of body.matchAll(/\\(?:newcommand|renewcommand|providecommand)\*?\s*(?:\{\s*)?\\([A-Za-z]+)/g)) defined.add(m[1]);
    for (const m of body.matchAll(/\\(?:def|gdef|edef|xdef)\s*\\([A-Za-z]+)/g)) defined.add(m[1]);
    const cmds = new Set<string>();
    for (const m of body.matchAll(/\\([A-Za-z]+)(?![A-Za-z])/g)) {
      if (m[1] && m[1].length <= 40 && !defined.has(m[1])) cmds.add(m[1]);
      if (cmds.size >= 64) break;
    }
    return `${delim}${[...cmds].map((c) => `\\providecommand{\\${c}}{\\operatorname{${c}}}`).join("")}${body}${delim}`;
  }));
}

export function normalizeSelectionMath(content: string): string {
  return mapOutsideCode(content, (segment) => {
    const pre = normalizeDisplayEnvironments(segment)
      .replace(/\\\[([\s\S]*?)\\\]/g, (_, m: string) => `\n$$\n${m.trim()}\n$$\n`)
      .replace(/\\\(([\s\S]*?)\\\)/g, (_, m: string) => `$${m.trim()}$`);
    const { text, segments } = protectMath(pre);
    let inside = false;
    const normalized = normalizeLatexTextCommands(text).split("\n").flatMap((line) => {
      const t = line.trim();
      if (t === "$$") { inside = !inside; return [line]; }
      if (inside || !t || CJK_TEXT.test(t)) return [line];
      const cmdCount = t.match(/\\[A-Za-z]+/g)?.length ?? 0;
      return BARE_DISPLAY_COMMAND.test(t) || (cmdCount >= 2 && /[_^=+*/<>-]/.test(t)) ? ["$$", t, "$$"] : [line];
    }).join("\n");
    return segments.reduce((acc, seg, i) => acc.replace(placeholder(i), () => seg), normalized);
  });
}

function useStreamingContent(content: string, streaming: boolean): string {
  const [snapshot, setSnapshot] = useState({ source: content, display: content, streaming });
  const frameRef = useRef<number | null>(null);
  let cur = snapshot;
  if (content !== snapshot.source || streaming !== snapshot.streaming) {
    const immediate = !streaming || !snapshot.streaming || !snapshot.source || !content.startsWith(snapshot.source);
    cur = { source: content, display: immediate ? content : snapshot.display, streaming };
    setSnapshot(cur);
  }
  useEffect(() => {
    if (cur.source === cur.display || !streaming) {
      if (frameRef.current !== null) cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    } else if (frameRef.current === null) {
      const frame = requestAnimationFrame(() => {
        if (frameRef.current !== frame) return;
        frameRef.current = null;
        setSnapshot((latest) => ({ ...latest, display: latest.source }));
      });
      frameRef.current = frame;
    }
  }, [cur.source, cur.display, streaming]);
  useEffect(() => () => { if (frameRef.current !== null) cancelAnimationFrame(frameRef.current); frameRef.current = null; }, []);
  return cur.display;
}

export default function MarkdownContent({ content, streaming = false, ...props }: MarkdownContentProps) {
  return <MarkdownBody content={useStreamingContent(content, streaming)} {...props} />;
}

const MarkdownBody = memo(function MarkdownBody({ content, className, onOpenLink, onContentRendered }: MarkdownContentProps) {
  const renderable = useMemo(() => addFallbackMacroDefinitions(normalizeSelectionMath(content)), [content]);
  useLayoutEffect(() => { onContentRendered?.(); }, [renderable, onContentRendered]);
  return (
    <div className={`markdown-content${className ? ` ${className}` : ""}`}>
      <ReactMarkdown
        remarkPlugins={[remarkGfm, remarkMath]}
        rehypePlugins={[[rehypeKatex, { throwOnError: false, strict: "ignore" }]]}
        skipHtml
        components={{
          a: ({ children, href, title }) => (
            <a href={href} title={title} target="_blank" rel="noreferrer"
              onClick={onOpenLink ? (e) => { e.preventDefault(); e.stopPropagation(); if (href) onOpenLink(href); } : undefined}>
              {children}
            </a>
          ),
          table: ({ children }) => <div className="markdown-table"><table>{children}</table></div>,
        }}
      >
        {renderable}
      </ReactMarkdown>
    </div>
  );
});
