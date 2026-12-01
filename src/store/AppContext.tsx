import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  ReactNode,
} from "react";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import { api } from "../lib/api";
import type {
  AppEvent,
  Config,
  DeviceView,
  HistoryEntry,
  IncomingRequestView,
  PairingEventView,
  StatsView,
  Toast,
  TransferView,
} from "../types";

interface AppContextValue {
  ready: boolean;
  config: Config | null;
  saveConfig: (c: Config) => Promise<void>;
  devices: DeviceView[];
  transfers: TransferView[];
  requests: IncomingRequestView[];
  pairings: PairingEventView[];
  history: HistoryEntry[];
  stats: StatsView | null;
  toasts: Toast[];
  toast: (level: Toast["level"], message: string) => void;
  dismissToast: (id: number) => void;
  refreshHistory: () => Promise<void>;
  refreshTransfers: () => Promise<void>;
}

const AppContext = createContext<AppContextValue | null>(null);

let toastSeq = 1;

export function AppProvider({ children }: { children: ReactNode }) {
  const [ready, setReady] = useState(false);
  const [config, setConfig] = useState<Config | null>(null);
  const [devices, setDevices] = useState<DeviceView[]>([]);
  const [transfers, setTransfers] = useState<TransferView[]>([]);
  const [requests, setRequests] = useState<IncomingRequestView[]>([]);
  const [pairings, setPairings] = useState<PairingEventView[]>([]);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [stats, setStats] = useState<StatsView | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const configRef = useRef<Config | null>(null);
  configRef.current = config;

  const toast = useCallback((level: Toast["level"], message: string) => {
    const id = toastSeq++;
    setToasts((t) => [...t.slice(-4), { id, level, message }]);
    setTimeout(() => {
      setToasts((t) => t.filter((x) => x.id !== id));
    }, 5000);
  }, []);

  const dismissToast = useCallback((id: number) => {
    setToasts((t) => t.filter((x) => x.id !== id));
  }, []);

  const refreshHistory = useCallback(async () => {
    try {
      setHistory(await api.getHistory());
    } catch (e) {
      console.error("history", e);
    }
  }, []);

  const refreshTransfers = useCallback(async () => {
    try {
      setTransfers(await api.getTransfers());
    } catch (e) {
      console.error("transfers", e);
    }
  }, []);

  // Initial load
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const [cfg, devs, trans, hist, st] = await Promise.all([
          api.getConfig(),
          api.getDevices(),
          api.getTransfers(),
          api.getHistory(),
          api.getStats(),
        ]);
        if (cancelled) return;
        setConfig(cfg);
        setDevices(devs);
        setTransfers(trans);
        setHistory(hist);
        setStats(st);
      } catch (e) {
        console.error("initial load failed", e);
      } finally {
        if (!cancelled) setReady(true);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // Event subscription
  useEffect(() => {
    let unlisten: UnlistenFn | null = null;
    let unlistenDone = false;

    listen<AppEvent>("app-event", (event) => {
      const payload = event.payload;
      switch (payload.kind) {
        case "devices":
          setDevices(payload.devices);
          break;
        case "transfer": {
          const t = payload.transfer;
          setTransfers((list) => {
            const idx = list.findIndex((x) => x.id === t.id);
            if (idx >= 0) {
              const copy = [...list];
              copy[idx] = t;
              return copy;
            }
            return [t, ...list];
          });
          if (isTerminal(t.status)) {
            void refreshHistory();
          }
          break;
        }
        case "incoming-request":
          setRequests((r) => [
            ...r.filter((x) => x.transferId !== payload.request.transferId),
            payload.request,
          ]);
          break;
        case "incoming-resolved":
          setRequests((r) => r.filter((x) => x.transferId !== payload.transferId));
          break;
        case "pairing": {
          const p = payload.pairing;
          setPairings((list) => {
            // Keep only the latest event per pairing session.
            const filtered = list.filter((x) => x.pairingId !== p.pairingId);
            if (p.phase === "success" || p.phase === "failed" || p.phase === "cancelled") {
              // Auto-dismiss terminal events after a moment; keep in list for
              // a short window so the UI can render the outcome.
              setTimeout(() => {
                setPairings((l) => l.filter((x) => x.pairingId !== p.pairingId));
              }, 4000);
            }
            return [...filtered, p];
          });
          break;
        }
        case "stats":
          setStats(payload.stats);
          break;
        case "toast":
          toast(
            payload.level === "error"
              ? "error"
              : payload.level === "warn"
                ? "warn"
                : "info",
            payload.message,
          );
          break;
        default:
          break;
      }
    }).then((fn) => {
      if (unlistenDone) fn();
      else unlisten = fn;
    });

    return () => {
      unlistenDone = true;
      unlisten?.();
    };
  }, [toast, refreshHistory]);

  // Expire stale requests (based on expiresAt from the backend)
  useEffect(() => {
    if (requests.length === 0) return;
    const timer = setInterval(() => {
      const now = Date.now();
      setRequests((r) => r.filter((x) => x.expiresAt > now));
    }, 1000);
    return () => clearInterval(timer);
  }, [requests.length]);

  const saveConfig = useCallback(
    async (c: Config) => {
      const saved = await api.setConfig(c);
      setConfig(saved);
      toast("info", saved.language === "tr" ? "Ayarlar kaydedildi" : "Settings saved");
    },
    [toast],
  );

  const value = useMemo(
    () => ({
      ready,
      config,
      saveConfig,
      devices,
      transfers,
      requests,
      pairings,
      history,
      stats,
      toasts,
      toast,
      dismissToast,
      refreshHistory,
      refreshTransfers,
    }),
    [
      ready,
      config,
      saveConfig,
      devices,
      transfers,
      requests,
      pairings,
      history,
      stats,
      toasts,
      toast,
      dismissToast,
      refreshHistory,
      refreshTransfers,
    ],
  );

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}

function isTerminal(status: string): boolean {
  return ["completed", "cancelled", "rejected", "failed"].includes(status);
}

export function useApp(): AppContextValue {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("AppProvider missing");
  return ctx;
}
