import { useRef } from "react";
import { Archive, Copy, Download, LoaderCircle, Power, RefreshCw, ShieldCheck, Upload } from "lucide-react";
import { useTranslation } from "react-i18next";
import { SettingsReveal } from "./SettingsReveal";
import { ToggleSwitch } from "./SettingsControls";

interface SystemSettingsSectionsProps {
  lastExportPath: string | null;
  exporting: boolean;
  autostart: boolean;
  autostartLoading: boolean;
  autostartMinimized: boolean;
  autostartMinimizedLoading: boolean;
  appVersion: string;
  updateStatusText: string;
  latestAvailableVersion: string | null;
  updateChecking: boolean;
  onExport: () => void;
  onCopyExportPath: () => void;
  onImport: (json: string) => Promise<void>;
  onTestPaste: () => void;
  onToggleAutostart: () => void;
  onToggleAutostartMinimized: () => void;
  onUpdateAction: () => void;
}

export default function SystemSettingsSections(props: SystemSettingsSectionsProps) {
  const { t } = useTranslation();
  const importInputRef = useRef<HTMLInputElement | null>(null);

  return (
    <>
      <section className="settings-card">
        <div className="settings-section-header">
          <Archive size={15} className="icon-accent" />
          <h2 className="settings-section-title">{t("settings.data")}</h2>
        </div>
        <div className="settings-data-actions">
          <button className="btn-ghost settings-data-action" onClick={props.onExport} disabled={props.exporting} aria-busy={props.exporting}>
            {props.exporting ? <LoaderCircle size={13} className="animate-spin" aria-hidden="true" /> : <Download size={13} />}{t("settings.exportConfig")}
          </button>
          <button className="btn-ghost settings-data-action" onClick={() => importInputRef.current?.click()}>
            <Upload size={13} />{t("settings.importConfig")}
          </button>
          <input
            ref={importInputRef} className="settings-visually-hidden" type="file" accept=".json,application/json" aria-label={t("settings.importConfig")}
            onChange={(event) => { const file = event.target.files?.[0]; event.target.value = ""; if (file) void file.text().then(props.onImport); }}
          />
        </div>
        {props.lastExportPath && (
          <div className="export-path-row">
            <div className="export-path-body">
              <span className="export-path-label">{t("settings.exportPath")}</span>
              <code className="export-path-value" title={props.lastExportPath}>{props.lastExportPath}</code>
            </div>
            <button type="button" className="export-path-copy" onClick={props.onCopyExportPath} aria-label={t("settings.copyExportPath")} title={t("settings.copyExportPath")}>
              <Copy size={13} />
            </button>
          </div>
        )}
      </section>

      <section className="settings-card">
        <div className="settings-section-header">
          <ShieldCheck size={15} className="icon-accent" />
          <h2 className="settings-section-title">{t("settings.permissions")}</h2>
        </div>
        <div className="permission-list">
          <div className="settings-row">
            <div className="permission-item">
              <ShieldCheck size={14} className="icon-tertiary" />
              <span className="permission-label">{t("settings.accessibilityPaste")}</span>
            </div>
            <button className="test-btn" onClick={props.onTestPaste}>{t("common.test")}</button>
          </div>
        </div>
      </section>

      <section className="settings-card" data-nav-id="startup">
        <div className="settings-section-header">
          <Power size={15} className="icon-accent" />
          <h2 className="settings-section-title">{t("settings.startup")}</h2>
        </div>
        <div className="settings-row">
          <span className="permission-label">{t("settings.autostart")}</span>
          <ToggleSwitch checked={props.autostart} dataActive={props.autostart} ariaBusy={props.autostartLoading} disabled={props.autostartLoading} label={t("settings.autostart")} onClick={props.onToggleAutostart} />
        </div>
        <SettingsReveal open={props.autostart}>
          <div className="settings-row settings-startup-option">
            <div className="settings-column settings-startup-copy">
              <span className="permission-label">{t("settings.autostartMinimized")}</span>
              <p id="autostart-minimized-hint" className="settings-hint">{t("settings.autostartMinimizedHint")}</p>
            </div>
            <ToggleSwitch checked={props.autostartMinimized} dataActive={props.autostartMinimized} ariaBusy={props.autostartMinimizedLoading} disabled={props.autostartMinimizedLoading} label={t("settings.autostartMinimized")} ariaDescribedBy="autostart-minimized-hint" onClick={props.onToggleAutostartMinimized} />
          </div>
        </SettingsReveal>
      </section>

      <section className="settings-card">
        <div className="settings-section-header">
          <RefreshCw size={15} className="icon-accent" />
          <h2 className="settings-section-title">{t("settings.update")}</h2>
        </div>
        <div className="settings-row settings-update-row">
          <div className="permission-item settings-update-copy">
            <RefreshCw size={14} className="icon-tertiary" />
            <div className="settings-column settings-update-details">
              <span className="permission-label">{t("settings.checkAppUpdate")}</span>
              <p className="settings-hint">{props.updateStatusText || t("settings.currentVersion", { version: props.appVersion || "..." })}</p>
              {props.latestAvailableVersion && <p className="settings-hint">{t("settings.newVersionAvailable", { version: props.latestAvailableVersion })}</p>}
            </div>
          </div>
          <button className="test-btn settings-update-button" onClick={props.onUpdateAction} disabled={props.updateChecking}>
            {props.updateChecking ? t("settings.checking") : props.latestAvailableVersion ? t("settings.goToDownload") : t("settings.checkUpdate")}
          </button>
        </div>
        {props.latestAvailableVersion && <p className="settings-hint settings-update-source">{t("settings.updateSource")}</p>}
      </section>
    </>
  );
}
