import { useCallback, useEffect, useState } from "react";
import { I18nProvider } from "./i18n";
import { AppProvider, useApp } from "./store/AppContext";
import { Sidebar } from "./components/Sidebar";
import { Toasts } from "./components/Toasts";
import { PairingDialogs } from "./components/PinDialog";
import { Dashboard } from "./pages/Dashboard";
import { Devices } from "./pages/Devices";
import { SendFiles } from "./pages/SendFiles";
import { Incoming } from "./pages/Incoming";
import { History } from "./pages/History";
import { Settings } from "./pages/Settings";
import type { PageId, StagedFile } from "./types";

function themeClass(theme: string): string {
  if (theme === "dark") return "dark";
  if (theme === "light") return "";
  // system
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "";
}

function Shell() {
  const { ready, config, devices, requests, pairings } = useApp();
  const [page, setPage] = useState<PageId>("dashboard");
  const [staged, setStaged] = useState<StagedFile[]>([]);

  // Theme management
  useEffect(() => {
    const apply = () => {
      const cls = themeClass(config?.theme ?? "system");
      document.documentElement.classList.toggle("dark", cls === "dark");
    };
    apply();
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [config?.theme]);

  const goToSend = useCallback((files: StagedFile[]) => {
    setStaged(files);
    setPage("send");
  }, []);

  if (!ready || !config) {
    return (
      <div className="flex h-full items-center justify-center">
        <div className="flex flex-col items-center gap-3">
          <div className="h-8 w-8 animate-spin rounded-full border-2 border-blue-600 border-t-transparent" />
          <div className="text-sm muted">LocalDrop</div>
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full">
      <Sidebar
        page={page}
        onNavigate={setPage}
        deviceCount={devices.filter((d) => d.online).length}
        requestCount={requests.length}
      />
      <main className="relative flex-1 overflow-y-auto">
        <div key={page} className="fade-slide mx-auto max-w-5xl px-8 py-7">
          {page === "dashboard" && <Dashboard onQuickSend={goToSend} />}
          {page === "devices" && <Devices onSend={goToSend} />}
          {page === "send" && (
            <SendFiles staged={staged} setStaged={setStaged} onDone={() => setPage("incoming")} />
          )}
          {page === "incoming" && <Incoming />}
          {page === "history" && <History />}
          {page === "settings" && <Settings />}
        </div>
      </main>
      <Toasts />
      {/* Pairing modals take precedence */}
      {pairings.length > 0 && <PairingDialogs />}
    </div>
  );
}

export default function App() {
  return (
    <I18nProvider>
      <AppProvider>
        <Shell />
      </AppProvider>
    </I18nProvider>
  );
}
