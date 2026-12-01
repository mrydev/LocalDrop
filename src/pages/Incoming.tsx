import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { useI18n } from "../i18n";
import { useApp } from "../store/AppContext";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import { TransferCard } from "../components/TransferCard";
import { EmptyState } from "../components/EmptyState";
import {
  ArrowDownToLine,
  Check,
  FolderOpen,
  Inbox,
  Loader2,
  X,
} from "lucide-react";

export function Incoming() {
  const { t } = useI18n();
  const { requests, transfers, config, toast } = useApp();
  const [destinations, setDestinations] = useState<Record<string, string>>({});
  const [responding, setResponding] = useState<string | null>(null);

  useEffect(() => {
    // Default destination per request = last used folder (when enabled),
    // falling back to the configured download dir.
    const fallback = config?.lastDestination ?? config?.downloadDir ?? "";
    const next: Record<string, string> = {};
    for (const r of requests) {
      next[r.transferId] = destinations[r.transferId] ?? fallback;
    }
    setDestinations(next);
    // Countdown display refresh
    const timer = setInterval(() => {
      const now = Date.now();
      for (const r of requests) {
        const el = document.getElementById(`countdown-${r.transferId}`);
        if (el) {
          const remain = Math.max(0, Math.round((r.expiresAt - now) / 1000));
          el.textContent = `${Math.floor(remain / 60)}:${String(remain % 60).padStart(2, "0")}`;
        }
      }
    }, 500);
    return () => clearInterval(timer);
  }, [requests, config?.downloadDir, config?.lastDestination]);

  const respond = async (transferId: string, accepted: boolean) => {
    if (responding) return;
    setResponding(transferId);
    try {
      await api.respondIncoming(transferId, accepted, destinations[transferId] || undefined);
    } catch (e) {
      toast("error", String(e));
    } finally {
      setResponding(null);
    }
  };

  const pickDir = async (transferId: string) => {
    const dir = await open({ directory: true, title: t("incoming.saveTo") });
    if (dir && typeof dir === "string") {
      setDestinations((d) => ({ ...d, [transferId]: dir }));
    }
  };

  const incoming = transfers.filter(
    (x) => x.direction === "in" && !["completed", "cancelled", "rejected", "failed"].includes(x.status),
  );

  return (
    <div className="space-y-6">
      <header>
        <h1 className="text-2xl font-bold tracking-tight">{t("incoming.title")}</h1>
        <p className="text-sm muted">{t("incoming.subtitle")}</p>
      </header>

      {/* Pending requests */}
      <section>
        <h2 className="section-title mb-3">{t("incoming.requests")}</h2>
        {requests.length === 0 ? (
          <div className="card">
            <EmptyState icon={<Inbox className="h-6 w-6" />} title={t("incoming.noRequests")} />
          </div>
        ) : (
          <div className="space-y-3">
            {requests.map((r) => (
              <div key={r.transferId} className="card border-blue-300/60 p-5 dark:border-blue-500/30">
                <div className="flex items-start gap-4">
                  <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-blue-100 text-blue-600 dark:bg-blue-500/15 dark:text-blue-400">
                    <ArrowDownToLine className="h-5 w-5" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-sm font-bold">{r.peerName}</span>
                      <span className="text-xs muted">{t("incoming.wantsToSend", { n: r.totalCount, s: r.totalCount === 1 ? "" : "s", size: formatBytes(r.totalSize) })}</span>
                      <span
                        id={`countdown-${r.transferId}`}
                        className="chip bg-zinc-100 font-mono text-zinc-500 dark:bg-zinc-800 dark:text-zinc-400"
                      >
                        2:00
                      </span>
                    </div>
                    {r.note && (
                      <div className="mt-1 text-xs italic muted">“{r.note}”</div>
                    )}
                    <details className="mt-2">
                      <summary className="cursor-pointer text-xs font-medium text-blue-600 dark:text-blue-400">
                        {r.files.length} {t("common.files")}
                      </summary>
                      <div className="mt-1 max-h-40 space-y-0.5 overflow-y-auto">
                        {r.files.map((f, i) => (
                          <div key={i} className="flex justify-between gap-4 text-[11px]">
                            <span className="truncate">{f.name}</span>
                            <span className="shrink-0 muted">{formatBytes(f.size)}</span>
                          </div>
                        ))}
                      </div>
                    </details>

                    {/* Destination */}
                    <div className="mt-3 flex items-center gap-2">
                      <div className="label !mb-0">{t("incoming.saveTo")}</div>
                      <span className="truncate text-xs font-medium" title={destinations[r.transferId]}>
                        {destinations[r.transferId]}
                      </span>
                      <button
                        className="btn-ghost !p-1.5"
                        title={t("incoming.changeDir")}
                        onClick={() => pickDir(r.transferId)}
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                      </button>
                    </div>

                    <div className="mt-4 flex gap-2">
                      <button
                        className="btn-success flex-1"
                        disabled={responding === r.transferId}
                        onClick={() => respond(r.transferId, true)}
                      >
                        {responding === r.transferId ? (
                          <Loader2 className="h-4 w-4 animate-spin" />
                        ) : (
                          <Check className="h-4 w-4" />
                        )}
                        {t("common.accept")}
                      </button>
                      <button
                        className="btn-danger flex-1"
                        disabled={responding === r.transferId}
                        onClick={() => respond(r.transferId, false)}
                      >
                        <X className="h-4 w-4" />
                        {t("common.reject")}
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Active incoming */}
      <section>
        <h2 className="section-title mb-3">{t("incoming.active")}</h2>
        {incoming.length === 0 ? (
          <div className="card">
            <EmptyState icon={<ArrowDownToLine className="h-6 w-6" />} title={t("incoming.noActive")} />
          </div>
        ) : (
          <div className="space-y-3">
            {incoming.map((x) => (
              <TransferCard key={x.id} transfer={x} />
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
