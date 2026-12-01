import { useI18n } from "../i18n";
import type { PageId } from "../types";
import {
  LayoutDashboard,
  MonitorSmartphone,
  SendHorizonal,
  Inbox,
  HistoryIcon,
  Settings,
  Waypoints,
} from "lucide-react";
const items: { id: PageId; key: string; icon: typeof LayoutDashboard }[] = [
  { id: "dashboard", key: "nav.dashboard", icon: LayoutDashboard },
  { id: "devices", key: "nav.devices", icon: MonitorSmartphone },
  { id: "send", key: "nav.send", icon: SendHorizonal },
  { id: "incoming", key: "nav.incoming", icon: Inbox },
  { id: "history", key: "nav.history", icon: HistoryIcon },
  { id: "settings", key: "nav.settings", icon: Settings },
];

export function Sidebar({
  page,
  onNavigate,
  deviceCount,
  requestCount,
}: {
  page: PageId;
  onNavigate: (p: PageId) => void;
  deviceCount: number;
  requestCount: number;
}) {
  const { t } = useI18n();
  return (
    <aside className="flex h-full w-60 shrink-0 flex-col border-r border-zinc-200/80 bg-white/60 px-3 py-4 dark:border-zinc-800/70 dark:bg-zinc-900/40">
      <div className="mb-6 flex items-center gap-2.5 px-2">
        <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-blue-600 to-indigo-500 shadow-lg shadow-blue-600/25">
          <Waypoints className="h-5 w-5 text-white" strokeWidth={2.2} />
        </div>
        <div>
          <div className="text-[15px] font-bold tracking-tight">LocalDrop</div>
          <div className="text-[11px] muted">{t("app.tagline")}</div>
        </div>
      </div>

      <nav className="flex flex-col gap-1">
        {items.map(({ id, key, icon: Icon }) => (
          <button
            key={id}
            className={`sidebar-item ${page === id ? "active" : ""}`}
            onClick={() => onNavigate(id)}
          >
            <Icon className="h-[18px] w-[18px]" strokeWidth={2} />
            <span className="flex-1 text-left">{t(key)}</span>
            {id === "devices" && deviceCount > 0 && (
              <span className="chip bg-blue-100 text-blue-700 dark:bg-blue-500/15 dark:text-blue-300">
                {deviceCount}
              </span>
            )}
            {id === "incoming" && requestCount > 0 && (
              <span className="chip animate-pulse bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300">
                {requestCount}
              </span>
            )}
          </button>
        ))}
      </nav>

      <div className="mt-auto px-2 text-[11px] muted select-none">
        LocalDrop v1.0.0
      </div>
    </aside>
  );
}
