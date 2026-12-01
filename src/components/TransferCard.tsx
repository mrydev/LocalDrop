import { useState } from "react";
import { useI18n } from "../i18n";
import { api } from "../lib/api";
import { formatBytes, formatEta, formatSpeed, percent } from "../lib/format";
import type { TransferView } from "../types";
import { ProgressBar } from "./ProgressBar";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  CheckCircle2,
  ChevronDown,
  CircleX,
  Clock,
  FileWarning,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  X,
} from "lucide-react";

function statusStyle(status: string): string {
  switch (status) {
    case "completed":
      return "bg-emerald-100 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300";
    case "failed":
    case "rejected":
      return "bg-red-100 text-red-700 dark:bg-red-500/15 dark:text-red-300";
    case "cancelled":
      return "bg-zinc-200 text-zinc-600 dark:bg-zinc-700/50 dark:text-zinc-300";
    case "paused":
      return "bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300";
    case "inProgress":
      return "bg-blue-100 text-blue-700 dark:bg-blue-500/15 dark:text-blue-300";
    default:
      return "bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400";
  }
}

export function TransferCard({ transfer }: { transfer: TransferView }) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const isIn = transfer.direction === "in";
  const active = ["inProgress", "connecting", "waitingAccept", "reconnecting", "pairing"].includes(
    transfer.status,
  );
  // Finished transfers fade into the background: completed transfers the
  // most (they are archived), error states stay a bit more visible.
  const terminal = ["completed", "cancelled", "rejected", "failed"].includes(transfer.status);
  const fade = transfer.status === "completed" ? "opacity-55" : terminal ? "opacity-75" : "";
  const p = percent(transfer.totalTransferred, transfer.totalSize);
  const canPause = transfer.status === "inProgress";
  const canResume = transfer.status === "paused";

  return (
    <div className={`card p-4 fade-slide transition-opacity duration-500 ${fade}`}>
      <div className="flex items-center gap-3">
        <div
          className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-xl ${
            terminal
              ? "bg-zinc-100 text-zinc-400 dark:bg-zinc-800 dark:text-zinc-500"
              : isIn
                ? "bg-blue-100 text-blue-600 dark:bg-blue-500/15 dark:text-blue-400"
                : "bg-violet-100 text-violet-600 dark:bg-violet-500/15 dark:text-violet-400"
          }`}
        >
          {isIn ? <ArrowDownToLine className="h-5 w-5" /> : <ArrowUpFromLine className="h-5 w-5" />}
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-sm font-semibold">
              {isIn ? t("incoming.from", { name: transfer.peerName }) : transfer.peerName}
            </span>
            <span className={`chip ${statusStyle(transfer.status)}`}>
              {["connecting", "reconnecting", "pairing", "waitingAccept", "cancelling"].includes(
                transfer.status,
              ) && <Loader2 className="h-3 w-3 animate-spin" />}
              {t(`status.${transfer.status}`)}
            </span>
          </div>
          <div className="mt-0.5 flex items-center gap-2 text-xs muted">
            <span>
              {transfer.files.length} {t("common.files")}
            </span>
            <span>·</span>
            <span>{formatBytes(transfer.totalSize)}</span>
            {transfer.status === "inProgress" && transfer.speed > 0 && (
              <>
                <span>·</span>
                <span>{formatSpeed(transfer.speed)}</span>
                <span>·</span>
                <span className="inline-flex items-center gap-1">
                  <Clock className="h-3 w-3" />
                  {formatEta(transfer.etaSecs)}
                </span>
              </>
            )}
          </div>
        </div>

        <div className="flex items-center gap-1">
          {canPause && (
            <button
              className="btn-ghost !p-2"
              title={t("common.pause")}
              onClick={() => api.pauseTransfer(transfer.id).catch(console.error)}
            >
              <Pause className="h-4 w-4" />
            </button>
          )}
          {canResume && (
            <button
              className="btn-ghost !p-2"
              title={t("common.resume")}
              onClick={() => api.resumeTransfer(transfer.id).catch(console.error)}
            >
              <Play className="h-4 w-4" />
            </button>
          )}
          {active && (
            <button
              className="btn-ghost !p-2 hover:!text-red-500"
              title={t("common.cancel")}
              onClick={() => api.cancelTransfer(transfer.id).catch(console.error)}
            >
              <X className="h-4 w-4" />
            </button>
          )}
          {transfer.status === "completed" && (
            <CheckCircle2 className="h-5 w-5 text-emerald-500" />
          )}
          {["failed", "rejected", "interrupted"].includes(transfer.status) && (
            <FileWarning className="h-5 w-5 text-red-400" />
          )}
          {transfer.status === "cancelled" && <CircleX className="h-5 w-5 text-zinc-400" />}
          <button
            className="btn-ghost !p-2"
            onClick={() => setExpanded((e) => !e)}
            title="details"
          >
            <ChevronDown
              className={`h-4 w-4 transition-transform ${expanded ? "rotate-180" : ""}`}
            />
          </button>
        </div>
      </div>

      {(active || transfer.status === "paused") && (
        <div className="mt-3 flex items-center gap-3">
          <div className="flex-1">
            <ProgressBar
              done={transfer.totalTransferred}
              total={transfer.totalSize}
              status={transfer.status}
            />
          </div>
          <span className="w-12 text-right text-xs font-semibold tabular-nums">
            {p.toFixed(0)}%
          </span>
        </div>
      )}

      {transfer.error && (
        <div className="mt-2 rounded-lg bg-red-50 px-3 py-2 text-xs text-red-600 dark:bg-red-950/40 dark:text-red-400">
          {transfer.error}
        </div>
      )}

      {transfer.destination && (
        <div className="mt-2 truncate text-[11px] muted">→ {transfer.destination}</div>
      )}

      {expanded && (
        <div className="mt-3 divide-y divide-zinc-100 dark:divide-zinc-800 border-t border-zinc-100 dark:border-zinc-800 pt-1">
          {transfer.files.map((f) => (
            <div key={f.id} className="flex items-center gap-3 py-1.5 text-xs">
              <span className="flex-1 truncate" title={f.name}>
                {f.status === "done" ? (
                  <CheckCircle2 className="mr-1.5 inline h-3.5 w-3.5 text-emerald-500" />
                ) : f.status === "active" ? (
                  <Loader2 className="mr-1.5 inline h-3.5 w-3.5 animate-spin text-blue-500" />
                ) : f.status === "failed" ? (
                  <CircleX className="mr-1.5 inline h-3.5 w-3.5 text-red-400" />
                ) : (
                  <RefreshCw className="mr-1.5 inline h-3.5 w-3.5 text-zinc-400" />
                )}
                {f.name}
              </span>
              <span className="w-20 shrink-0 text-right tabular-nums muted">
                {formatBytes(f.transferred)} / {formatBytes(f.size)}
              </span>
            </div>
          ))}
          {transfer.note && (
            <div className="py-1.5 text-xs muted italic">“{transfer.note}”</div>
          )}
        </div>
      )}
    </div>
  );
}
