import { useEffect, useState } from "react";
import { Database } from "lucide-react";
import { toast } from "sonner";
import { useTranslation } from "react-i18next";
import { setHistorySettings } from "@/api/tauri";
import type { HistorySettings, UserProfile } from "@/types";

const DEFAULT_SETTINGS: HistorySettings = { enabled: false, save_audio: false, retention_days: 90 };

export default function HistorySettingsSection({ profile, onSaved }: { profile: UserProfile | null; onSaved: () => void }) {
  const { t } = useTranslation();
  const [settings, setSettings] = useState<HistorySettings>(DEFAULT_SETTINGS);
  const [saving, setSaving] = useState(false);

  useEffect(() => { setSettings(profile?.history_settings ?? DEFAULT_SETTINGS); }, [profile?.history_settings]);

  const persist = async (next: HistorySettings) => {
    const normalized = { ...next, save_audio: next.enabled ? next.save_audio : false };
    setSettings(normalized);
    setSaving(true);
    try {
      await setHistorySettings(normalized.enabled, normalized.save_audio, normalized.retention_days);
      onSaved();
    } catch {
      setSettings(profile?.history_settings ?? DEFAULT_SETTINGS);
      onSaved();
      toast.error(t("settings.historySaveFailed"));
    } finally { setSaving(false); }
  };

  return (
    <section className="settings-card" data-nav-id="history-settings">
      <div className="settings-section-header">
        <Database size={15} className="icon-accent" />
        <h2 className="settings-section-title">{t("settings.historySettings")}</h2>
      </div>
      <div className="settings-column history-settings-column">
        <p className="settings-hint settings-hint-flush">{t("settings.historySettingsHint")}</p>
        {([
          ["enabled", "settings.historyEnabled", "settings.historyEnabledHint", false],
          ["save_audio", "settings.historySaveAudio", "settings.historySaveAudioHint", !settings.enabled],
        ] as const).map(([field, labelKey, hintKey, disabled]) => (
          <div key={field} className="settings-row">
            <div className="settings-column history-setting-copy">
              <span className="permission-label">{t(labelKey)}</span>
              <span className="settings-hint settings-hint-flush">{t(hintKey)}</span>
            </div>
            <button
              type="button" role="switch" aria-checked={settings[field]} aria-label={t(labelKey)}
              className="toggle-switch" data-active={settings[field]} disabled={disabled || saving}
              onClick={() => { void persist({ ...settings, [field]: !settings[field] }); }}
            >
              <div className="toggle-knob" />
            </button>
          </div>
        ))}
        <label className="settings-column history-retention-field">
          <span className="permission-label">{t("settings.historyRetention")}</span>
          <select
            className="settings-input" value={settings.retention_days} disabled={!settings.enabled || saving}
            onChange={(e) => { void persist({ ...settings, retention_days: Number(e.target.value) }); }}
          >
            {([[30, "30"], [90, "90"], [365, "365"], [0, "Forever"]] as const).map(([value, suffix]) => (
              <option key={value} value={value}>{t(`settings.historyRetention${suffix}`)}</option>
            ))}
          </select>
        </label>
      </div>
    </section>
  );
}
