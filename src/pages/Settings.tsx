import { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { useI18n, Lang } from "../i18n";
import { useApp } from "../store/AppContext";
import { api } from "../lib/api";
import { Toggle } from "../components/Toggle";
import { formatTimestamp } from "../lib/format";
import type { Config, NetworkInfoView } from "../types";
import {
  Cog,
  FolderOpen,
  Globe,
  HardDriveDownload,
  KeyRound,
  Loader2,
  Network,
  Save,
  ScrollText,
  ShieldCheck,
  Stethoscope,
  Trash2,
  Wrench,
} from "lucide-react";

export function Settings() {
  const { t, setLang, lang } = useI18n();
  const { config, saveConfig, stats, toast } = useApp();
  const [draft, setDraft] = useState<Config | null>(null);
  const [saving, setSaving] = useState(false);
  const [net, setNet] = useState<NetworkInfoView | null>(null);

  useEffect(() => {
    if (config && !draft) setDraft(structuredClone(config));
  }, [config, draft]);

  useEffect(() => {
    api.getNetworkInfo().then(setNet).catch(console.error);
  }, []);

  const dirty = useMemo(
    () => JSON.stringify(draft) !== JSON.stringify(config),
    [draft, config],
  );

  if (!draft) return null;

  const set = <K extends keyof Config>(key: K, value: Config[K]) => {
    setDraft((d) => (d ? { ...d, [key]: value } : d));
  };

  const save = async () => {
    if (saving) return;
    setSaving(true);
    try {
      await saveConfig(draft);
      if (draft.language !== lang) setLang(draft.language);
    } catch (e) {
      toast("error", String(e));
    } finally {
      setSaving(false);
    }
  };

  const pickDownloadDir = async () => {
    const dir = await open({ directory: true, title: t("settings.downloadDir") });
    if (dir && typeof dir === "string") set("downloadDir", dir);
  };

  return (
    <div className="space-y-6">
      <header className="flex items-end justify-between">
        <div>
          <h1 className="text-2xl font-bold tracking-tight">{t("settings.title")}</h1>
        </div>
        <button className="btn-primary" disabled={!dirty || saving} onClick={save}>
          {saving ? <Loader2 className="h-4 w-4 animate-spin" /> : <Save className="h-4 w-4" />}
          {t("common.save")}
        </button>
      </header>

      {/* General */}
      <section className="card p-5">
        <SectionTitle icon={<Cog className="h-4 w-4" />} title={t("settings.general")} />
        <div className="mt-4 grid gap-4 md:grid-cols-2">
          <div>
            <div className="label">{t("settings.deviceName")}</div>
            <input
              className="input"
              value={draft.deviceName}
              onChange={(e) => set("deviceName", e.target.value)}
            />
            <p className="mt-1 text-[11px] muted">{t("settings.deviceNameHint")}</p>
          </div>
          <div>
            <div className="label">{t("settings.language")}</div>
            <select
              className="input"
              value={draft.language}
              onChange={(e) => set("language", e.target.value as Lang)}
            >
              <option value="en">English</option>
              <option value="tr">Türkçe</option>
            </select>
          </div>
          <div>
            <div className="label">{t("settings.theme")}</div>
            <div className="flex gap-2">
              {(
                [
                  ["system", t("settings.themeSystem")],
                  ["light", t("settings.themeLight")],
                  ["dark", t("settings.themeDark")],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  onClick={() => set("theme", value)}
                  className={`btn flex-1 !py-1.5 !text-xs ${
                    draft.theme === value
                      ? "bg-blue-600 text-white shadow-sm"
                      : "bg-zinc-200/70 text-zinc-700 hover:bg-zinc-300/70 dark:bg-zinc-800 dark:text-zinc-300"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>
          <div>
            <div className="label">{t("settings.downloadDir")}</div>
            <div className="flex gap-2">
              <input
                className="input"
                value={draft.downloadDir}
                onChange={(e) => set("downloadDir", e.target.value)}
              />
              <button className="btn-secondary shrink-0 !px-3" onClick={pickDownloadDir}>
                <FolderOpen className="h-4 w-4" />
              </button>
            </div>
          </div>
        </div>
        <div className="mt-4 space-y-3">
          <Row
            label={t("settings.closeToTray")}
            hint={t("settings.closeToTrayHint")}
            checked={draft.closeToTray}
            onChange={(v) => set("closeToTray", v)}
          />
          <Row
            label={t("settings.startWithWindows")}
            checked={draft.startWithWindows}
            onChange={(v) => set("startWithWindows", v)}
          />
          <Row
            label={t("settings.notifications")}
            hint={t("settings.notificationsHint")}
            checked={draft.notificationsEnabled}
            onChange={(v) => set("notificationsEnabled", v)}
          />
        </div>
      </section>

      {/* Transfers */}
      <section className="card p-5">
        <SectionTitle icon={<HardDriveDownload className="h-4 w-4" />} title={t("settings.transfers")} />
        <div className="mt-4 grid gap-4 md:grid-cols-2">
          <div>
            <div className="label">{t("settings.speedLimit")}</div>
            <input
              className="input"
              type="number"
              min={0}
              max={10000}
              value={draft.speedLimitMbps}
              onChange={(e) => set("speedLimitMbps", Math.max(0, Number(e.target.value) || 0))}
            />
            <p className="mt-1 text-[11px] muted">{t("settings.speedLimitHint")}</p>
          </div>
        </div>
        <div className="mt-4 space-y-3">
          <Row
            label={t("settings.autoAccept")}
            hint={t("settings.autoAcceptHint")}
            checked={draft.autoAcceptTrusted}
            onChange={(v) => set("autoAcceptTrusted", v)}
          />
          <Row
            label={t("settings.rememberDestination")}
            hint={t("settings.rememberDestinationHint")}
            checked={draft.rememberLastDestination}
            onChange={(v) => set("rememberLastDestination", v)}
          />
        </div>
      </section>

      {/* Security */}
      <section className="card p-5">
        <SectionTitle icon={<ShieldCheck className="h-4 w-4" />} title={t("settings.security")} />
        <div className="label mt-4">{t("settings.trustedDevices")}</div>
        {draft.trustedDevices.length === 0 ? (
          <p className="text-xs muted">{t("settings.noTrusted")}</p>
        ) : (
          <div className="divide-y divide-zinc-100 dark:divide-zinc-800">
            {draft.trustedDevices.map((d) => (
              <div key={d.fingerprint} className="flex items-center gap-3 py-2.5">
                <KeyRound className="h-4 w-4 shrink-0 text-emerald-500" />
                <div className="min-w-0 flex-1">
                  <div className="text-sm font-medium">{d.name}</div>
                  <div className="truncate font-mono text-[10px] muted" title={d.fingerprint}>
                    {d.fingerprint.slice(0, 32)}…
                  </div>
                </div>
                <span className="text-[11px] muted">{formatTimestamp(d.addedAt)}</span>
                <button
                  className="btn-ghost !p-2 hover:!text-red-500"
                  title={t("devices.unpair")}
                  onClick={() =>
                    set(
                      "trustedDevices",
                      draft.trustedDevices.filter((x) => x.fingerprint !== d.fingerprint),
                    )
                  }
                >
                  <Trash2 className="h-4 w-4" />
                </button>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Network */}
      <section className="card p-5">
        <SectionTitle icon={<Network className="h-4 w-4" />} title={t("settings.network")} />
        <div className="mt-4 grid gap-4 md:grid-cols-2">
          <div>
            <div className="label">{t("settings.port")}</div>
            <input
              className="input"
              type="number"
              min={1024}
              max={65535}
              value={draft.port}
              onChange={(e) => set("port", Math.min(65535, Math.max(1024, Number(e.target.value) || 53310)))}
            />
            <p className="mt-1 text-[11px] muted">{t("settings.portHint")}</p>
          </div>
          <div>
            <div className="label">{t("settings.interfaces")}</div>
            <div className="space-y-1">
              {(net?.interfaces ?? []).map((i, idx) => (
                <div key={idx} className="flex items-center gap-2 text-xs">
                  <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
                  <span className="font-medium">{i.ip}</span>
                  <span className="muted">/{i.netmask}</span>
                  <span className="truncate text-[10px] muted">{i.name}</span>
                </div>
              ))}
              {net?.mdnsRunning && (
                <div className="flex items-center gap-2 text-xs">
                  <Globe className="h-3 w-3 text-blue-500" />
                  <span className="muted">mDNS</span>
                </div>
              )}
            </div>
          </div>
        </div>
      </section>

      {/* Diagnostics */}
      <section className="card p-5">
        <SectionTitle icon={<Stethoscope className="h-4 w-4" />} title={t("settings.diagnostics")} />
        <div className="mt-4 flex flex-wrap gap-2">
          <button
            className="btn-secondary"
            onClick={() => api.openLogsFolder().catch((e) => toast("error", String(e)))}
          >
            <ScrollText className="h-4 w-4" />
            {t("settings.openLogs")}
          </button>
          <button
            className="btn-secondary"
            onClick={() => api.openDownloadsFolder().catch((e) => toast("error", String(e)))}
          >
            <FolderOpen className="h-4 w-4" />
            {t("settings.openDownloads")}
          </button>
        </div>
        <div className="mt-4 space-y-3">
          <Row
            label={t("settings.debugLogs")}
            hint={t("settings.debugLogsHint")}
            checked={draft.debugLogs}
            onChange={(v) => set("debugLogs", v)}
          />
        </div>
      </section>

      {/* About */}
      <section className="card p-5">
        <SectionTitle icon={<Wrench className="h-4 w-4" />} title={t("settings.about")} />
        <div className="mt-3 space-y-1 text-xs muted">
          <div>
            {t("settings.version")}: <span className="font-semibold text-zinc-700 dark:text-zinc-300">1.0.0</span>
          </div>
          <div>
            Rust · Tauri 2 · React · TLS 1.3 · SHA-256
          </div>
          <div>
            {t("dashboard.uptime")}: {Math.floor((stats?.uptimeSecs ?? 0) / 60)} min
          </div>
        </div>
      </section>
    </div>
  );
}

function SectionTitle({ icon, title }: { icon: React.ReactNode; title: string }) {
  return (
    <div className="flex items-center gap-2">
      <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-blue-100 text-blue-600 dark:bg-blue-500/15 dark:text-blue-400">
        {icon}
      </div>
      <h2 className="text-sm font-bold uppercase tracking-wide">{title}</h2>
    </div>
  );
}

function Row({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-4">
      <div>
        <div className="text-sm font-medium">{label}</div>
        {hint && <div className="text-[11px] muted">{hint}</div>}
      </div>
      <Toggle checked={checked} onChange={onChange} />
    </div>
  );
}
