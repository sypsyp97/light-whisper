import { getCurrentWindow } from "@tauri-apps/api/window";
import { PADDING } from "@/lib/constants";

export default function TitleBar({ title, leftAction, rightActions }: {
  title: string; leftAction?: React.ReactNode; rightActions?: React.ReactNode;
}) {
  const startDrag = (e: React.MouseEvent) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest("button,input,select,textarea,a,[data-no-drag]")) return;
    e.preventDefault();
    getCurrentWindow().startDragging();
  };

  return (
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions
    <header onMouseDown={startDrag} className="title-bar" style={{ padding: `0 ${PADDING - 8}px`, justifyContent: rightActions ? "space-between" : "flex-start" }}>
      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
        {leftAction}
        <span className={`title-text${!leftAction ? " title-text-indented" : ""}`}>{title}</span>
      </div>
      {rightActions && <div style={{ display: "flex", alignItems: "center", gap: 2 }}>{rightActions}</div>}
    </header>
  );
}
