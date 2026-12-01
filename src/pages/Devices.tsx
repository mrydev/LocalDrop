import { useState } from "react";
import { useI18n } from "../i18n";
import { useApp } from "../store/AppContext";
import { api } from "../lib/api";
import { DeviceAvatar } from "../components/DeviceAvatar";
import { EmptyState } from "../components/EmptyState";
import { timeAgo } from "../lib/format";
import type { DeviceView, StagedFile } from "../types";
import {
  Loader2,
  MonitorSmartphone,
  Plus,
  SendHorizonal,
  ShieldCheck,
  ShieldQuestion,
  Trash2,
  Unplug,
  Activity,
} from "lucide-react";

export function Devices({ onSend }: { onSend: (files: StagedFile[]) => void }) {
  const { t } = useI18n();
  const { devices, toast, config } = useApp();
  const [host, setHost] = useState("");
  const [adding, setAdding] = useState(false);
  const [pinging, setPinging] = useState<Record<string, number | "err" | "loading">>({});

  const addManual = async () => {
    const value = host.trim();
    if (!value || adding) return;
    setAdding(true);
    try {
      const device = await api.addManualDevice(value, config?.port);
      setHost("");
      toast("success", `${device.name} ${t("toast.added").toLowerCase()}`);
    } catch (e) {
      toast("error", String(e));
    } finally {
      setAdding(false);
    }
  };

  const ping = async (d: DeviceView) => {
    setPinging((p) => ({ ...p, [d.id]: "loading" }));
    try {
      const ms = await api.pingDevice(d.id);
      setPinging((p) => ({ ...p, [d.id]: ms }));
    } catch {
      setPinging((p) => ({ ...p, [d.id]: "err" }));
    }
  };

  const unpair = (d: DeviceView) => {
    if (confirm(t("devices.confirmUnpair", { name: d.name }))) {
      api.unpairDevice(d.id).catch((e) => toast("error", String(e)));
    }
  };

  const forget = (d: DeviceView) => {
    const manual = config?.manualDevices.find(
      (m) => m.fingerprint === d.id,
    );
    if (manual && confirm(t("devices.confirmForget", { name: d.name }))) {
      api
        .removeManualDevice(manual.host, manual.port)
        .then((ok) => {
          if (ok && d.trusted) return api.unpairDevice(d.id);
        })
        .catch((e) => toast("error", String(e)));
    } else {
      unpair(d);
    }
  };

  const pair = (d: DeviceView) => {
    api.startPairing(d.id).catch((e) => toast("error", String(e)));
  };

  return (
    <div className="space-y-6">
      <header>
        <h1 className="text-2xl font-bold tracking-tight">{t("devices.title")}</h1>
        <p className="text-sm muted">{t("devices.subtitle")}</p>
      </header>

      {/* Manual add */}
      <section className="card p-4">
        <div className="label">{t("devices.addManual")}</div>
        <div className="flex gap-2">
          <input
            className="input"
            placeholder={t("devices.addManualPlaceholder")}
            value={host}
            onChange={(e) => setHost(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && addManual()}
          />
          <button className="btn-primary shrink-0" disabled={!host.trim() || adding} onClick={addManual}>
            {adding ? <Loader2 className="h-4 w-4 animate-spin" /> : <Plus className="h-4 w-4" />}
            {t("common.add")}
          </button>
        </div>
        <p className="mt-2 text-xs muted">{t("devices.addManualHint")}</p>
      </section>

      {/* Device list */}
      {devices.length === 0 ? (
        <div className="card">
          <EmptyState
            icon={<MonitorSmartphone className="h-6 w-6" />}
            title={t("dashboard.noDevices")}
            hint={t("dashboard.noDevicesHint")}
          />
        </div>
      ) : (
        <section className="space-y-3">
          {devices.map((d) => {
            const pingResult = pinging[d.id];
            return (
              <div key={d.id} className="card card-hover flex items-center gap-4 p-4">
                <DeviceAvatar device={d} size={44} />
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate text-sm font-semibold">{d.name}</span>
                    <span className={d.online ? "status-online" : "status-offline"} />
                    {d.trusted ? (
                      <span className="chip bg-emerald-100 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300">
                        <ShieldCheck className="h-3 w-3" />
                        {t("devices.paired")}
                      </span>
                    ) : (
                      <span className="chip bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300">
                        <ShieldQuestion className="h-3 w-3" />
                        {t("common.unpaired")}
                      </span>
                    )}
                    {d.manual && (
                      <span className="chip bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">
                        {t("devices.manual")}
                      </span>
                    )}
                  </div>
                  <div className="mt-0.5 flex items-center gap-2 text-xs muted">
                    <span className="truncate">{d.addresses[0] ?? "—"}</span>
                    <span>·</span>
                    <span className="truncate">
                      {t("devices.lastSeen")}: {timeAgo(d.lastSeen, "en")}
                    </span>
                    {pingResult !== undefined && (
                      <>
                        <span>·</span>
                        {pingResult === "loading" ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : pingResult === "err" ? (
                          <span className="text-red-500">✕</span>
                        ) : (
                          <span className="inline-flex items-center gap-1 text-emerald-600 dark:text-emerald-400">
                            <Activity className="h-3 w-3" />
                            {pingResult.toFixed(0)} ms
                          </span>
                        )}
                      </>
                    )}
                  </div>
                  {!d.trusted && (
                    <div className="mt-1 text-[11px] text-amber-600 dark:text-amber-400">
                      {t("devices.unpairedHint")}
                    </div>
                  )}
                </div>

                <div className="flex shrink-0 items-center gap-1.5">
                  <button
                    className="btn-ghost !p-2"
                    title={t("devices.ping")}
                    onClick={() => ping(d)}
                    disabled={!d.online}
                  >
                    <Activity className="h-4 w-4" />
                  </button>
                  {!d.trusted && (
                    <button
                      className="btn-secondary !px-3"
                      onClick={() => pair(d)}
                      disabled={!d.online}
                    >
                      <ShieldQuestion className="h-4 w-4" />
                      {t("devices.pair")}
                    </button>
                  )}
                  <button
                    className="btn-primary !px-3"
                    disabled={!d.online}
                    onClick={() => onSend([])}
                  >
                    <SendHorizonal className="h-4 w-4" />
                    {t("devices.sendFiles")}
                  </button>
                  {d.trusted && (
                    <button
                      className="btn-ghost !p-2 hover:!text-red-500"
                      title={t("devices.unpair")}
                      onClick={() => unpair(d)}
                    >
                      <Unplug className="h-4 w-4" />
                    </button>
                  )}
                  {d.manual && (
                    <button
                      className="btn-ghost !p-2 hover:!text-red-500"
                      title={t("devices.forget")}
                      onClick={() => forget(d)}
                    >
                      <Trash2 className="h-4 w-4" />
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </section>
      )}
    </div>
  );
}
