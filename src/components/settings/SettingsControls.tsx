import { useEffect, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { ChevronsUpDown } from "lucide-react";
import { copyToClipboard, getLlmReasoningSupport } from "@/api/tauri";
import type { ApiFormat, AiModelInfo, LlmReasoningMode, LlmReasoningSupport } from "@/types";

export interface PickerBinding {
  open: boolean;
  expanded: boolean;
  toggle: () => void;
  close: () => void;
  setRef: (node: HTMLDivElement | null) => void;
  popoverClass: string;
}

export function bindPicker<T extends string>(
  picker: {
    isOpen: (id: T) => boolean; isExpanded: (id: T) => boolean; toggle: (id: T) => void;
    close: () => void; setRef: (id: T) => (node: HTMLDivElement | null) => void; popoverClass: (id: T) => string;
  },
  id: T,
): PickerBinding {
  return {
    open: picker.isOpen(id), expanded: picker.isExpanded(id), toggle: () => picker.toggle(id),
    close: picker.close, setRef: picker.setRef(id), popoverClass: picker.popoverClass(id),
  };
}

export function ToggleSwitch({
  checked, label, ariaLabelledBy, ariaDescribedBy, ariaBusy, disabled, dataActive, className = "", style, onClick,
}: {
  checked: boolean; label?: string; ariaLabelledBy?: string; ariaDescribedBy?: string; ariaBusy?: boolean;
  disabled?: boolean; dataActive?: boolean; className?: string; style?: CSSProperties; onClick: () => void;
}) {
  return (
    <button
      type="button" role="switch" aria-checked={checked} aria-label={label}
      aria-labelledby={ariaLabelledBy} aria-describedby={ariaDescribedBy} aria-busy={ariaBusy}
      disabled={disabled} data-active={dataActive}
      className={className ? `toggle-switch ${className}` : "toggle-switch"} style={style} onClick={onClick}
    >
      <div className="toggle-knob" />
    </button>
  );
}

export function OptionPicker({
  binding, ariaLabel, triggerContent, triggerClassName = "", triggerDisabled = false, triggerTitle,
  triggerStyle, shellClassName = "picker-shell", shellStyle, chevronSize = 14, search, children, popoverFooter,
}: {
  binding: PickerBinding; ariaLabel: string; triggerContent: ReactNode; triggerClassName?: string;
  triggerDisabled?: boolean; triggerTitle?: string; triggerStyle?: CSSProperties;
  shellClassName?: string; shellStyle?: CSSProperties; chevronSize?: number;
  search?: {
    value: string; onChange: (value: string) => void; placeholder: string; ariaLabel: string;
    inputRef?: RefObject<HTMLInputElement | null>; autoFocus?: boolean; toolbar?: boolean;
  };
  children: ReactNode; popoverFooter?: ReactNode;
}) {
  const searchInput = search ? (
    <input
      ref={search.inputRef} type="text" className="settings-input picker-search-input"
      placeholder={search.placeholder} aria-label={search.ariaLabel} value={search.value}
      onChange={(e) => search.onChange(e.target.value)} autoFocus={search.autoFocus}
    />
  ) : null;

  return (
    <div className={shellClassName || undefined} ref={binding.setRef} style={shellStyle}>
      <button
        type="button" className={triggerClassName ? `picker-trigger ${triggerClassName}` : "picker-trigger"}
        data-open={binding.open} aria-haspopup="listbox" aria-expanded={binding.expanded} aria-label={ariaLabel}
        disabled={triggerDisabled} title={triggerTitle} style={triggerStyle}
        onClick={() => { if (!triggerDisabled) binding.toggle(); }}
      >
        {triggerContent}
        <ChevronsUpDown size={chevronSize} className="icon-tertiary" style={{ flexShrink: 0 }} />
      </button>
      {binding.open && (
        <div className={binding.popoverClass}>
          {searchInput ? (search?.toolbar ? <div className="picker-toolbar">{searchInput}</div> : searchInput) : null}
          <div className="picker-list" role="listbox">{children}</div>
          {popoverFooter}
        </div>
      )}
    </div>
  );
}

export function ModelComboPicker({
  binding, value, onChange, onBlur, placeholder, ariaLabel, openListLabel, hint, search, onSearchChange,
  searchPlaceholder, searchAriaLabel, searchInputRef, onSelect, onRefresh, loading, fetchingLabel,
  refreshLabel, sourceHint, useAsModelLabel, useAsModelDesc, models, defaultOwner, emptyText,
  shellStyle, keyPrefix = "", onToggle, hintAfterPopover = false,
}: {
  binding: PickerBinding; value: string; onChange: (value: string) => void; onBlur?: () => void;
  placeholder: string; ariaLabel: string; openListLabel: string; hint?: ReactNode; search: string;
  onSearchChange: (value: string) => void; searchPlaceholder: string; searchAriaLabel: string;
  searchInputRef?: RefObject<HTMLInputElement | null>; onSelect: (id: string) => void; onRefresh: () => void;
  loading: boolean; fetchingLabel: string; refreshLabel: string; sourceHint?: string;
  useAsModelLabel: string; useAsModelDesc: string; models: AiModelInfo[]; defaultOwner: string;
  emptyText: string; shellStyle?: CSSProperties; keyPrefix?: string; onToggle?: () => void; hintAfterPopover?: boolean;
}) {
  return (
    <div className="picker-shell" ref={binding.setRef} style={shellStyle}>
      <div className="picker-inline-row">
        <input
          type="text" className="settings-input" placeholder={placeholder} aria-label={ariaLabel}
          value={value} onChange={(e) => onChange(e.target.value)} onBlur={onBlur}
        />
        <button
          type="button" className="picker-inline-button" data-open={binding.open}
          aria-haspopup="listbox" aria-expanded={binding.expanded}
          onClick={onToggle ?? binding.toggle} aria-label={openListLabel} title={openListLabel}
        >
          <ChevronsUpDown size={14} className="icon-tertiary" />
        </button>
      </div>
      {!hintAfterPopover && hint}
      {binding.open && (
        <div className={binding.popoverClass}>
          <div className="picker-toolbar">
            <input
              ref={searchInputRef} type="text" className="settings-input picker-search-input"
              placeholder={searchPlaceholder} aria-label={searchAriaLabel} value={search}
              onChange={(e) => onSearchChange(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && search.trim()) { e.preventDefault(); onSelect(search); } }}
            />
            <button type="button" className="btn-ghost btn-ghost-sm" onClick={onRefresh} disabled={loading} style={{ opacity: loading ? 0.7 : 1 }}>
              {loading ? fetchingLabel : refreshLabel}
            </button>
          </div>
          {sourceHint && <p className="settings-hint" style={{ margin: 0 }}>{sourceHint}</p>}
          {search.trim() ? (
            <button type="button" className="picker-option picker-option-action" onClick={() => onSelect(search)}>
              <span className="picker-option-copy"><strong>{useAsModelLabel}</strong><span>{useAsModelDesc}</span></span>
            </button>
          ) : null}
          <div className="picker-list" role="listbox">
            {models.length > 0 ? models.map((m) => (
              <button key={`${keyPrefix}${m.id}`} type="button" className="picker-option" data-active={value === m.id} onClick={() => onSelect(m.id)}>
                <span className="picker-option-copy"><strong>{m.displayName || m.id}</strong><span>{m.ownedBy || defaultOwner}</span></span>
              </button>
            )) : <div className="picker-empty">{emptyText}</div>}
          </div>
        </div>
      )}
      {hintAfterPopover && hint}
    </div>
  );
}

export function AuthModeToggle<M extends "api_key" | "oauth">({
  label, mode, apiKeyLabel, oauthLabel, apiKeyHint, oauthHint, onChange,
}: {
  label: string; mode: M; apiKeyLabel: string; oauthLabel: string;
  apiKeyHint: string; oauthHint: string; onChange: (mode: M) => void;
}) {
  return (
    <div className="settings-column" style={{ gap: 6 }}>
      <span className="settings-option-desc">{label}</span>
      <div role="radiogroup" aria-label={label} className="openai-auth-mode-toggle">
        {([["api_key", apiKeyLabel], ["oauth", oauthLabel]] as const).map(([value, text]) => (
          <button
            key={value} type="button" role="radio" aria-checked={mode === value} data-active={mode === value}
            className="openai-auth-mode-toggle-btn" onClick={() => onChange(value as M)}
          >
            {text}
          </button>
        ))}
      </div>
      <p className="settings-hint" style={{ margin: 0 }}>{mode === "oauth" ? oauthHint : apiKeyHint}</p>
    </div>
  );
}

export function OAuthActionBlock({
  label, hint, extra, signInId, loggedIn, loading, workingLabel, reauthLabel, loginLabel,
  deviceCodeLoginLabel, logoutLabel, onLogin, onDeviceCodeStart, onLogout, deviceCode,
  deviceCodeReadyLabel, deviceCodeContinueLabel, copyLabel, onDeviceCodeComplete, footer,
}: {
  label: string; hint: string; extra?: ReactNode; signInId?: string; loggedIn: boolean; loading: boolean;
  workingLabel: string; reauthLabel: string; loginLabel: string; deviceCodeLoginLabel: string; logoutLabel: string;
  onLogin: () => void; onDeviceCodeStart: () => void; onLogout: () => void;
  deviceCode: { verificationUrl: string; userCode: string } | null;
  deviceCodeReadyLabel: string; deviceCodeContinueLabel: string; copyLabel: string;
  onDeviceCodeComplete: () => void; footer?: ReactNode;
}) {
  const btnStyle = { opacity: loading ? 0.7 : 1 };
  return (
    <div className="settings-column" style={{ gap: 6 }}>
      <span className="settings-option-desc">{label}</span>
      <p className="settings-hint" style={{ margin: 0 }}>{hint}</p>
      {extra}
      <div className="settings-row" style={{ gap: 8, alignItems: "center" }}>
        <button type="button" id={signInId} className="test-btn" onClick={onLogin} disabled={loading} style={btnStyle}>
          {loading ? workingLabel : loggedIn ? reauthLabel : loginLabel}
        </button>
        <button type="button" className="btn-ghost btn-ghost-sm" onClick={loggedIn ? onLogout : onDeviceCodeStart} disabled={loading} style={btnStyle}>
          {loggedIn ? logoutLabel : deviceCodeLoginLabel}
        </button>
      </div>
      {deviceCode && !loggedIn ? (
        <div className="settings-column" style={{ gap: 6 }}>
          <p className="settings-hint" style={{ margin: 0 }}>{deviceCodeReadyLabel}</p>
          <code className="settings-hint" style={{ margin: 0, wordBreak: "break-all" }}>{deviceCode.verificationUrl}</code>
          <div className="settings-row" style={{ gap: 8, alignItems: "center", flexWrap: "wrap" }}>
            <code style={{ fontSize: 16, fontWeight: 700, letterSpacing: 0 }}>{deviceCode.userCode}</code>
            <button type="button" className="btn-ghost btn-ghost-sm" onClick={() => { void copyToClipboard(deviceCode.userCode); }}>{copyLabel}</button>
            <button type="button" className="test-btn" onClick={onDeviceCodeComplete} disabled={loading} style={btnStyle}>
              {loading ? workingLabel : deviceCodeContinueLabel}
            </button>
          </div>
        </div>
      ) : null}
      {footer}
    </div>
  );
}

export function filterModels(models: AiModelInfo[], search: string): AiModelInfo[] {
  const kw = search.trim().toLowerCase();
  return kw
    ? models.filter((m) => m.id.toLowerCase().includes(kw) || (m.displayName ?? "").toLowerCase().includes(kw) || (m.ownedBy ?? "").toLowerCase().includes(kw))
    : models;
}

export function filterProviders<T extends { label: string; desc: string; baseUrl: string }>(providers: T[], search: string): T[] {
  const kw = search.trim().toLowerCase();
  return kw ? providers.filter((p) => `${p.label} ${p.desc} ${p.baseUrl}`.toLowerCase().includes(kw)) : providers;
}

export function useReasoningSupport(
  target: { provider: string; baseUrl: string; model: string; apiFormat: ApiFormat },
  mode: LlmReasoningMode, detectingLabel: string, unavailableLabel: string,
): LlmReasoningSupport {
  const [support, setSupport] = useState<LlmReasoningSupport>({ supported: false, strategy: null, summary: detectingLabel });
  useEffect(() => {
    let cancelled = false;
    setSupport({ supported: false, strategy: null, summary: detectingLabel });
    void getLlmReasoningSupport(target.provider, target.baseUrl || undefined, target.model || undefined, target.apiFormat, mode)
      .then((next) => { if (!cancelled) setSupport(next); })
      .catch(() => { if (!cancelled) setSupport({ supported: false, strategy: null, summary: unavailableLabel }); });
    return () => { cancelled = true; };
  }, [detectingLabel, mode, target, unavailableLabel]);
  return support;
}
