import { useRef } from "react";
import { BookOpenText, Check, Copy, GripVertical, Languages, Search, WandSparkles, X } from "lucide-react";
import { normalizeSelectionText } from "./selectionPolicy";

export type SelectionToolbarAction = "translate" | "explain" | "optimize" | "copy" | "search";

const DEFAULT_LABELS = {
  toolbar: "划词助手", translate: "翻译", explain: "解释", optimize: "优化",
  copy: "复制", copied: "已复制", search: "搜索", close: "关闭", selected: "已选择", drag: "拖动窗口",
};

interface SelectionToolbarProps {
  selectionText: string;
  onAction(action: SelectionToolbarAction): void;
  onStartDrag(): void;
  onClose?: () => void;
  copied?: boolean;
  busy?: boolean;
  labels?: Partial<typeof DEFAULT_LABELS>;
}

export function SelectionToolbar({
  selectionText, onAction, onStartDrag, onClose, copied = false, busy = false, labels: overrides,
}: SelectionToolbarProps) {
  const closeHandledByPointer = useRef(false);
  const labels = { ...DEFAULT_LABELS, ...overrides };
  const hasSelection = Boolean(normalizeSelectionText(selectionText));

  const actions: Array<[SelectionToolbarAction, string, React.ReactNode]> = [
    ["translate", labels.translate, <Languages size={15} />],
    ["explain", labels.explain, <BookOpenText size={15} />],
    ["optimize", labels.optimize, <WandSparkles size={15} />],
    ["copy", labels.copy, copied ? <Check size={15} /> : <Copy size={15} />],
    ["search", labels.search, <Search size={15} />],
  ];

  return (
    <div className="selection-toolbar" role="toolbar" aria-label={labels.toolbar} onPointerDown={(e) => e.stopPropagation()}>
      <div
        className="selection-preview-row" aria-label={labels.drag} title={labels.drag}
        onPointerDown={(e) => { if (e.button === 0) { e.stopPropagation(); onStartDrag(); } }}
      >
        <div className="selection-brand" aria-hidden="true">轻</div>
        <div className="selection-preview-copy">
          <span>{labels.selected}</span>
          <p title={selectionText}>{selectionText}</p>
        </div>
        <GripVertical className="selection-drag-handle" size={16} aria-hidden="true" />
        {onClose ? (
          <button
            type="button" tabIndex={-1} className="selection-close" aria-label={labels.close} title={labels.close}
            onPointerDown={(e) => {
              e.stopPropagation();
              closeHandledByPointer.current = true;
              onClose();
              window.setTimeout(() => { closeHandledByPointer.current = false; }, 0);
            }}
            onClick={() => {
              if (closeHandledByPointer.current) { closeHandledByPointer.current = false; return; }
              onClose();
            }}
          >
            <X size={16} />
          </button>
        ) : null}
      </div>
      <div className="selection-actions">
        {actions.map(([action, label, icon]) => (
          <button
            key={action} type="button" tabIndex={-1} disabled={!hasSelection || busy}
            aria-label={label} title={label}
            onPointerDown={(e) => e.stopPropagation()} onClick={() => onAction(action)}
          >
            {icon}<span>{action === "copy" && copied ? labels.copied : label}</span>
          </button>
        ))}
      </div>
    </div>
  );
}
