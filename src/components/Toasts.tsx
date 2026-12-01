import { useApp } from "../store/AppContext";
import { CheckCircle2, Info, TriangleAlert, X, XCircle } from "lucide-react";

export function Toasts() {
  const { toasts, dismissToast } = useApp();
  if (toasts.length === 0) return null;
  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-[60] flex w-80 flex-col gap-2">
      {toasts.map((t) => (
        <div
          key={t.id}
          className="toast-enter card pointer-events-auto flex items-start gap-2.5 p-3 !bg-white/95 dark:!bg-zinc-900/95 shadow-lg"
        >
          {t.level === "success" && <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-emerald-500" />}
          {t.level === "error" && <XCircle className="mt-0.5 h-4 w-4 shrink-0 text-red-500" />}
          {t.level === "warn" && <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0 text-amber-500" />}
          {t.level === "info" && <Info className="mt-0.5 h-4 w-4 shrink-0 text-blue-500" />}
          <div className="flex-1 text-xs leading-relaxed">{t.message}</div>
          <button className="btn-ghost !p-0.5" onClick={() => dismissToast(t.id)}>
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
