import { useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useI18n } from "../i18n";
import { useApp } from "../store/AppContext";
import { api } from "../lib/api";
import { formatBytes, formatSpeed, formatUptime } from "../lib/format";
import { StatCard } from "../components/StatCard";
import { TransferCard } from "../components/TransferCard";
import { DeviceAvatar } from "../components/DeviceAvatar";
import { EmptyState } from "../components/EmptyState";
import type { NetworkInfoView, StagedFile } from "../types";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  Check,
  Copy,
  Laptop,
  MonitorSmartphone,
  Radar,
  SendHorizonal,
  Upload,
  Wifi,
  WifiOff,
} from "lucide-react";

export function Dashboard({ onQuickSend }: { onQuickSend: (files: StagedFile[]) => void }) {
  const { t } = useI18n();
  const { config, devices, transfers, stats } = useApp();
  const [net, setNet] = useState<NetworkInfoView | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const dragDepth = useRef(0);

  useEffect(() => {
    api.getNetworkInfo().then(setNet).catch(console.error);
    const timer = setInterval(() => api.getNetworkInfo().then(setNet).catch(() => {}), 5000);
    return () => clearInterval(timer);
  }, []);

  useEffect(() => {
    const webview = getCurrentWebview();
    const unlisten = webview.onDragDropEvent((event) => {
      if (event.payload.type === "enter") {
        dragDepth.current++;
        setDragging(true);
      } else if (event.payload.type === "leave") {
        dragDepth.current = Math.max(0, dragDepth.current - 1);
        if (dragDepth.current === 0) setDragging(false);
      } else if (event.payload.type === "drop") {
        dragDepth.current = 0;
        setDragging(false);
        const paths = event.payload.paths;
        if (paths && paths.length > 0) {
          onQuickSend(paths.map((p) => ({ path: p, name: fileNameOf(p), size: 0, isDir: false })));
        }
      }
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [onQuickSend]);

  const online = devices.filter((d) => d.online);
  const active = transfers.filter(
    (x) => !["completed", "cancelled", "rejected", "failed"].includes(x.status),
  );
  const ips = useMemo(
    () => net?.interfaces.map((i) => i.ip).filter(Boolean) ?? [],
    [net],
  );
  const healthy = net?.serverRunning === true;

  const copy = (text: string, key: string) => {
    navigator.clipboard.writeText(text).catch(() => {});
    setCopied(key);
    setTimeout(() => setCopied(null), 1500);
  };

  return (
    <div className="space-y-6">
      <header className="flex items-end justify-between">
        <div>
          <h1 className="text-2xl font-bold tracking-tight">{t("dashboard.title")}</h1>
          <p className="text-sm muted">{t("dashboard.greeting")}</p>
        </div>
        <div
          className={`chip ${
            healthy
              ? "bg-emerald-100 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300"
              : "bg-red-100 text-red-700 dark:bg-red-500/15 dark:text-red-300"
          }`}
        >
          {healthy ? <Wifi className="h-3.5 w-3.5" /> : <WifiOff className="h-3.5 w-3.5" />}
          {healthy ? t("dashboard.online") : t("dashboard.offline")}
        </div>
      </header>

      {/* This device */}
      <section className="card flex flex-col gap-5 p-6 sm:flex-row sm:items-center">
        <div className="flex h-16 w-16 shrink-0 items-center justify-center rounded-2xl bg-gradient-to-br from-blue-600 to-indigo-500 shadow-lg shadow-blue-600/25">
          <Laptop className="h-8 w-8 text-white" />
        </div>
        <div className="grid flex-1 gap-x-8 gap-y-3 sm:grid-cols-2">
          <Field label={t("dashboard.thisDevice")} value={config?.deviceName ?? "—"} big />
          <Field
            label={t("dashboard.ipAddress")}
            value={ips.length > 0 ? ips.join(", ") : "—"}
            copyable={ips.length === 1 ? () => copy(ips[0], "ip") : undefined}
            copied={copied === "ip"}
          />
          <Field
            label={t("dashboard.port")}
            value={String(net?.port ?? config?.port ?? "—")}
            copyable={() => copy(String(net?.port ?? ""), "port")}
            copied={copied === "port"}
          />
          <Field
            label={t("dashboard.deviceId")}
            value={net ? `${net.deviceId.slice(0, 16)}…` : "—"}
            copyable={() => copy(net?.deviceId ?? "", "fp")}
            copied={copied === "fp"}
          />
        </div>
      </section>

      {/* Stats */}
      <section className="grid grid-cols-2 gap-4 lg:grid-cols-4">
        <StatCard
          icon={<MonitorSmartphone className="h-5 w-5" />}
          label={t("dashboard.discovered")}
          value={String(online.length)}
          sub={t("common.online")}
          accent="blue"
        />
        <StatCard
          icon={<Radar className="h-5 w-5" />}
          label={t("dashboard.activeTransfers")}
          value={String(active.length)}
          sub={`${active.filter((x) => x.direction === "in").length} ↓ / ${active.filter((x) => x.direction === "out").length} ↑`}
          accent="violet"
        />
        <StatCard
          icon={<ArrowUpFromLine className="h-5 w-5" />}
          label={t("dashboard.totalSent")}
          value={formatBytes(stats?.totalSent ?? 0)}
          sub={`${formatSpeed(stats?.sendSpeed ?? 0)} · ${t("dashboard.uptime")}: ${formatUptime(stats?.uptimeSecs ?? 0)}`}
          accent="green"
        />
        <StatCard
          icon={<ArrowDownToLine className="h-5 w-5" />}
          label={t("dashboard.totalReceived")}
          value={formatBytes(stats?.totalReceived ?? 0)}
          sub={formatSpeed(stats?.recvSpeed ?? 0)}
          accent="amber"
        />
      </section>

      {/* Quick send */}
      <section
        className={`card flex flex-col items-center justify-center gap-3 border-2 border-dashed p-10 transition-all ${
          dragging ? "drag-active" : "border-zinc-300/70 dark:border-zinc-600/60"
        }`}
      >
        <div className="flex h-12 w-12 items-center justify-center rounded-2xl bg-blue-100 text-blue-600 dark:bg-blue-500/15 dark:text-blue-400">
          <Upload className="h-6 w-6" />
        </div>
        <div className="text-sm font-semibold">{t("dashboard.dropHere")}</div>
        <div className="text-xs muted">{t("dashboard.dropHint")}</div>
      </section>

      {/* Active transfers */}
      <section>
        <h2 className="section-title mb-3">{t("dashboard.activeTransfers")}</h2>
        {active.length === 0 ? (
          <div className="card">
            <EmptyState icon={<SendHorizonal className="h-6 w-6" />} title={t("dashboard.noTransfers")} />
          </div>
        ) : (
          <div className="space-y-3">
            {active.slice(0, 5).map((x) => (
              <TransferCard key={x.id} transfer={x} />
            ))}
          </div>
        )}
      </section>

      {/* Devices preview */}
      <section>
        <h2 className="section-title mb-3">{t("dashboard.discovered")}</h2>
        {online.length === 0 ? (
          <div className="card">
            <EmptyState
              icon={<MonitorSmartphone className="h-6 w-6" />}
              title={t("dashboard.noDevices")}
              hint={t("dashboard.noDevicesHint")}
            />
            <p className="px-6 pb-5 text-center text-xs muted">{t("dashboard.firewallHint")}</p>
          </div>
        ) : (
          <div className="grid grid-cols-2 gap-3 md:grid-cols-3">
            {online.slice(0, 6).map((d) => (
              <div key={d.id} className="card card-hover flex items-center gap-3 p-3.5">
                <DeviceAvatar device={d} size={36} />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-sm font-semibold">{d.name}</div>
                  <div className="truncate text-[11px] muted">{d.addresses[0]}</div>
                </div>
                <span className={d.online ? "status-online" : "status-offline"} />
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}

function Field({
  label,
  value,
  big,
  copyable,
  copied,
}: {
  label: string;
  value: string;
  big?: boolean;
  copyable?: () => void;
  copied?: boolean;
}) {
  return (
    <div>
      <div className="label">{label}</div>
      <div className={`flex items-center gap-2 ${big ? "text-lg font-bold" : "text-sm font-medium"}`}>
        <span className="truncate">{value}</span>
        {copyable && (
          <button
            className="btn-ghost !p-1"
            onClick={copyable}
            title="copy"
          >
            {copied ? <Check className="h-3.5 w-3.5 text-emerald-500" /> : <Copy className="h-3.5 w-3.5" />}
          </button>
        )}
      </div>
    </div>
  );
}

function fileNameOf(path: string): string {
  const parts = path.replace(/\\/g, "/").split("/");
  return parts[parts.length - 1] || path;
}
