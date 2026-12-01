import { useMemo, useState } from "react";
import { useI18n } from "../i18n";
import { useApp } from "../store/AppContext";
import { api } from "../lib/api";
import { formatBytes, formatDuration, formatTimestamp } from "../lib/format";
import { EmptyState } from "../components/EmptyState";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  CheckCircle2,
  CircleX,
  FileWarning,
  HistoryIcon,
  Trash2,
} from "lucide-react";

type Filter = "all" | "sent" | "received" | "completed" | "failed";

export function History() {
  const { t } = useI18n();
  const { history, toast } = useApp();
  const [filter, setFilter] = useState<Filter>("all");

  const filtered = useMemo(() => {
    switch (filter) {
      case "sent":
        return history.filter((h) => h.direction === "out");
      case "received":
        return history.filter((h) => h.direction === "in");
      case "completed":
        return history.filter((h) => h.status === "completed");
      case "failed":
        return history.filter((h) => h.status !== "completed");
      default:
        return history;
    }
  }, [history, filter]);

  const clear = () => {
    if (confirm(t("history.confirmClear"))) {
      api.clearHistory().catch((e) => toast("error", String(e)));
    }
  };

  const filters: { id: Filter; label: string }[] = [
    { id: "all", label: t("history.filter.all") },
    { id: "sent", label: t("history.filter.sent") },
    { id: "received", label: t("history.filter.received") },
    { id: "completed", label: t("history.filter.completed") },
    { id: "failed", label: t("history.filter.failed") },
  ];

  return (
    <div className="space-y-6">
      <header className="flex items-end justify-between">
        <div>
          <h1 className="text-2xl font-bold tracking-tight">{t("history.title")}</h1>
          <p className="text-sm muted">{t("history.subtitle")}</p>
        </div>
        {history.length > 0 && (
          <button className="btn-secondary" onClick={clear}>
            <Trash2 className="h-4 w-4" />
            {t("history.clear")}
          </button>
        )}
      </header>

      <div className="flex flex-wrap gap-1.5">
        {filters.map((f) => (
          <button
            key={f.id}
            onClick={() => setFilter(f.id)}
            className={`chip cursor-pointer transition-all ${
              filter === f.id
                ? "bg-blue-600 text-white shadow-sm"
                : "bg-zinc-200/70 text-zinc-600 hover:bg-zinc-300/70 dark:bg-zinc-800 dark:text-zinc-400 dark:hover:bg-zinc-700"
            }`}
          >
            {f.label}
          </button>
        ))}
      </div>

      {filtered.length === 0 ? (
        <div className="card">
          <EmptyState icon={<HistoryIcon className="h-6 w-6" />} title={t("history.empty")} />
        </div>
      ) : (
        <div className="card divide-y divide-zinc-100 dark:divide-zinc-800">
          {filtered.map((h) => (
            <div key={h.id + h.startedAt} className="flex items-center gap-4 p-4">
              <div
                className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-xl ${
                  h.direction === "in"
                    ? "bg-blue-100 text-blue-600 dark:bg-blue-500/15 dark:text-blue-400"
                    : "bg-violet-100 text-violet-600 dark:bg-violet-500/15 dark:text-violet-400"
                }`}
              >
                {h.direction === "in" ? (
                  <ArrowDownToLine className="h-5 w-5" />
                ) : (
                  <ArrowUpFromLine className="h-5 w-5" />
                )}
              </div>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-sm font-semibold">
                    {h.direction === "in"
                      ? t("history.receivedFrom", { name: h.peerName })
                      : t("history.sentTo", { name: h.peerName })}
                  </span>
                  <StatusBadge status={h.status} />
                </div>
                <div className="mt-0.5 flex flex-wrap items-center gap-2 text-xs muted">
                  <span>{formatTimestamp(h.startedAt)}</span>
                  <span>·</span>
                  <span>{t("history.files", { n: h.totalCount })}</span>
                  <span>·</span>
                  <span>{formatBytes(h.totalSize)}</span>
                  <span>·</span>
                  <span>
                    {t("history.duration")}: {formatDuration(h.startedAt, h.finishedAt)}
                  </span>
                </div>
                {h.error && (
                  <div className="mt-1 text-xs text-red-500">{h.error}</div>
                )}
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function StatusBadge({ status }: { status: string }) {
  const { t } = useI18n();
  if (status === "completed") {
    return (
      <span className="chip bg-emerald-100 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300">
        <CheckCircle2 className="h-3 w-3" />
        {t("status.completed")}
      </span>
    );
  }
  if (status === "failed") {
    return (
      <span className="chip bg-red-100 text-red-700 dark:bg-red-500/15 dark:text-red-300">
        <FileWarning className="h-3 w-3" />
        {t("status.failed")}
      </span>
    );
  }
  if (status === "cancelled") {
    return (
      <span className="chip bg-zinc-200 text-zinc-600 dark:bg-zinc-700/60 dark:text-zinc-300">
        <CircleX className="h-3 w-3" />
        {t("status.cancelled")}
      </span>
    );
  }
  return (
    <span className="chip bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400">
      {t(`status.${status}`)}
    </span>
  );
}
