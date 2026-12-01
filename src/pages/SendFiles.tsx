import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { useI18n } from "../i18n";
import { useApp } from "../store/AppContext";
import { api } from "../lib/api";
import { DeviceAvatar } from "../components/DeviceAvatar";
import { EmptyState } from "../components/EmptyState";
import { TransferCard } from "../components/TransferCard";
import { formatBytes } from "../lib/format";
import type { StagedFile } from "../types";
import {
  File as FileIcon,
  Folder,
  Loader2,
  MonitorSmartphone,
  Plus,
  SendHorizonal,
  Trash2,
  Upload,
  X,
} from "lucide-react";

export function SendFiles({
  staged,
  setStaged,
  onDone,
}: {
  staged: StagedFile[];
  setStaged: (f: StagedFile[]) => void;
  onDone: () => void;
}) {
  const { t } = useI18n();
  const { devices, transfers, toast } = useApp();
  const [selected, setSelected] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const [sending, setSending] = useState(false);
  const [dragging, setDragging] = useState(false);
  const dragDepth = useRef(0);

  const online = devices.filter((d) => d.online);

  useEffect(() => {
    if (!selected && online.length > 0) {
      setSelected(online[0].id);
    }
  }, [online, selected]);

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
          addPaths(paths);
        }
      }
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  const addPaths = (paths: string[]) => {
    const existing = new Set(staged.map((s) => s.path));
    const fresh = paths
      .filter((p) => !existing.has(p))
      .map((p) => ({ path: p, name: fileNameOf(p), size: 0, isDir: false }));
    setStaged([...staged, ...fresh]);
  };

  const addFiles = async () => {
    const result = await open({ multiple: true, title: t("send.addFiles") });
    if (result && !Array.isArray(result) === false) {
      const paths = Array.isArray(result) ? result : [result];
      if (paths.length > 0) addPaths(paths);
    }
  };

  const addFolder = async () => {
    const result = await open({ directory: true, multiple: true, title: t("send.addFolder") });
    if (result) {
      const paths = Array.isArray(result) ? result : [result];
      if (paths.length > 0) addPaths(paths);
    }
  };

  const send = async () => {
    if (!selected || staged.length === 0 || sending) return;
    setSending(true);
    try {
      const id = await api.sendFiles(
        selected,
        staged.map((s) => s.path),
        note.trim() || undefined,
      );
      if (id) {
        setStaged([]);
        setNote("");
        onDone();
      }
    } catch (e) {
      toast("error", String(e));
    } finally {
      setSending(false);
    }
  };

  const outgoing = transfers.filter(
    (x) => x.direction === "out" && !["completed", "cancelled", "rejected", "failed"].includes(x.status),
  );

  return (
    <div className="space-y-6">
      <header>
        <h1 className="text-2xl font-bold tracking-tight">{t("send.title")}</h1>
        <p className="text-sm muted">{t("send.subtitle")}</p>
      </header>

      <div className="grid gap-6 lg:grid-cols-5">
        {/* Left: files */}
        <div className="space-y-4 lg:col-span-3">
          <section
            className={`card flex flex-col items-center justify-center gap-3 border-2 border-dashed p-8 transition-all ${
              dragging ? "drag-active" : "border-zinc-300/70 dark:border-zinc-600/60"
            }`}
          >
            <div className="flex h-11 w-11 items-center justify-center rounded-2xl bg-blue-100 text-blue-600 dark:bg-blue-500/15 dark:text-blue-400">
              <Upload className="h-5 w-5" />
            </div>
            <div className="text-sm font-semibold">{t("send.dropzone")}</div>
            <div className="text-xs muted">{t("send.dropzoneHint")}</div>
            <div className="mt-1 flex gap-2">
              <button className="btn-secondary" onClick={addFiles}>
                <Plus className="h-4 w-4" />
                {t("send.addFiles")}
              </button>
              <button className="btn-secondary" onClick={addFolder}>
                <Folder className="h-4 w-4" />
                {t("send.addFolder")}
              </button>
            </div>
          </section>

          {staged.length > 0 && (
            <section className="card p-4">
              <div className="mb-2 flex items-center justify-between">
                <div className="label !mb-0">
                  {t("send.staged")} ({staged.length})
                </div>
                <button className="btn-ghost !py-1 !text-xs" onClick={() => setStaged([])}>
                  <Trash2 className="h-3.5 w-3.5" />
                  {t("send.clearAll")}
                </button>
              </div>
              <div className="max-h-72 space-y-1 overflow-y-auto">
                {staged.map((f) => (
                  <div
                    key={f.path}
                    className="group flex items-center gap-2.5 rounded-lg px-2 py-1.5 hover:bg-zinc-100 dark:hover:bg-zinc-800/70"
                  >
                    <FileIcon className="h-4 w-4 shrink-0 text-zinc-400" />
                    <span className="flex-1 truncate text-xs" title={f.path}>
                      {f.name}
                    </span>
                    {f.size > 0 && (
                      <span className="shrink-0 text-[11px] muted">{formatBytes(f.size)}</span>
                    )}
                    <button
                      className="btn-ghost !p-1 opacity-0 group-hover:opacity-100"
                      onClick={() => setStaged(staged.filter((s) => s.path !== f.path))}
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            </section>
          )}
        </div>

        {/* Right: target + send */}
        <div className="space-y-4 lg:col-span-2">
          <section className="card p-4">
            <div className="label">{t("send.target")}</div>
            {online.length === 0 ? (
              <EmptyState
                icon={<MonitorSmartphone className="h-6 w-6" />}
                title={t("send.noDevices")}
                hint={t("send.noDevicesHint")}
              />
            ) : (
              <div className="space-y-2">
                {online.map((d) => (
                  <button
                    key={d.id}
                    onClick={() => setSelected(d.id)}
                    className={`flex w-full items-center gap-3 rounded-xl border p-3 text-left transition-all ${
                      selected === d.id
                        ? "border-blue-500 bg-blue-50/70 dark:bg-blue-950/30 shadow-sm"
                        : "border-zinc-200/70 hover:border-zinc-300 dark:border-zinc-700/60 dark:hover:border-zinc-600"
                    }`}
                  >
                    <DeviceAvatar device={d} size={34} />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm font-semibold">{d.name}</div>
                      <div className="truncate text-[11px] muted">{d.addresses[0]}</div>
                    </div>
                    {!d.trusted && (
                      <span className="chip bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300">
                        {t("common.unpaired")}
                      </span>
                    )}
                  </button>
                ))}
                <p className="text-[11px] muted">{t("send.trustedOnlyHint")}</p>
              </div>
            )}
          </section>

          <section className="card space-y-3 p-4">
            <div>
              <div className="label">{t("send.note")}</div>
              <textarea
                className="input min-h-[64px] resize-none"
                placeholder={t("send.notePlaceholder")}
                value={note}
                onChange={(e) => setNote(e.target.value)}
              />
            </div>
            <button
              className="btn-primary w-full !py-2.5"
              disabled={!selected || staged.length === 0 || sending}
              onClick={send}
            >
              {sending ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <SendHorizonal className="h-4 w-4" />
              )}
              {t("send.sendN", {
                n: staged.length,
                s: staged.length === 1 ? "" : "s",
              })}
            </button>
          </section>
        </div>
      </div>

      {outgoing.length > 0 && (
        <section className="space-y-3">
          {outgoing.map((x) => (
            <TransferCard key={x.id} transfer={x} />
          ))}
        </section>
      )}
    </div>
  );
}

function fileNameOf(path: string): string {
  const parts = path.replace(/\\/g, "/").split("/");
  return parts[parts.length - 1] || path;
}
