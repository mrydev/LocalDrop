import { useEffect, useRef, useState } from "react";
import { useI18n } from "../i18n";
import { api } from "../lib/api";
import type { PairingEventView } from "../types";
import { useApp } from "../store/AppContext";
import { KeyRound, Loader2, ShieldCheck, TriangleAlert } from "lucide-react";

function isTerminal(p: PairingEventView): boolean {
  return p.phase === "success" || p.phase === "failed" || p.phase === "cancelled";
}

export function PairingDialogs() {
  const { pairings } = useApp();
  const active = pairings.find((p) => !isTerminal(p)) ?? pairings[0];
  if (!active) return null;
  if (active.phase === "enter-pin") return <EnterPin pairing={active} />;
  if (active.phase === "show-pin") return <ShowPin pairing={active} />;
  if (isTerminal(active)) return <TerminalCard pairing={active} />;
  return null;
}

function TerminalCard({ pairing }: { pairing: PairingEventView }) {
  const { t } = useI18n();
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 backdrop-blur-[2px]">
      <div className="pop card w-full max-w-sm !bg-white dark:!bg-zinc-900 p-6 text-center shadow-2xl">
        {pairing.phase === "success" ? (
          <>
            <ShieldCheck className="mx-auto mb-3 h-12 w-12 text-emerald-500" />
            <div className="text-base font-semibold">
              {t("pairing.success", { name: pairing.deviceName })}
            </div>
          </>
        ) : (
          <>
            <TriangleAlert className="mx-auto mb-3 h-12 w-12 text-amber-500" />
            <div className="text-base font-semibold">
              {pairing.phase === "cancelled"
                ? t("pairing.cancelled")
                : t("pairing.failed", { reason: pairing.error ?? "" })}
            </div>
          </>
        )}
      </div>
    </div>
  );
}

function ShowPin({ pairing }: { pairing: PairingEventView }) {
  const { t } = useI18n();
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 backdrop-blur-[2px]">
      <div className="pop card w-full max-w-sm !bg-white dark:!bg-zinc-900 p-6 shadow-2xl">
        <div className="mb-1 text-center text-base font-semibold">
          {t("pairing.showTitle", { name: pairing.deviceName })}
        </div>
        <p className="mb-5 text-center text-xs muted">
          {t("pairing.showHint", { name: pairing.deviceName })}
        </p>
        {/* Wide enough for all 6 digits: text-3xl with letter spacing needs
            ~150px; a fixed w-24 (96px) box clipped the PIN to ~4 digits. */}
        <div className="mx-auto mb-4 flex h-24 min-w-[12.5rem] items-center justify-center rounded-2xl bg-gradient-to-br from-blue-600 to-indigo-500 px-5 shadow-lg shadow-blue-600/30">
          <span className="-mr-[0.25em] text-3xl font-black tracking-[0.25em] text-white">
            {pairing.pin}
          </span>
        </div>
        {pairing.code && (
          <div className="mb-4 text-center">
            <div className="label !mb-0.5 text-center">{t("pairing.code")}</div>
            <div className="font-mono text-sm font-bold tracking-widest">{pairing.code}</div>
            <div className="mt-1 text-[11px] muted">{t("pairing.codeHint")}</div>
          </div>
        )}
        <div className="flex items-center justify-center gap-2 text-xs muted">
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
          {t("pairing.waiting")}
        </div>
        <button
          className="btn-secondary mt-4 w-full"
          onClick={() => api.pairingCancel(pairing.pairingId).catch(console.error)}
        >
          {t("common.cancel")}
        </button>
      </div>
    </div>
  );
}

function EnterPin({ pairing }: { pairing: PairingEventView }) {
  const { t } = useI18n();
  const { toast } = useApp();
  const [pin, setPin] = useState("");
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const submit = async () => {
    if (pin.length !== 6 || busy) return;
    setBusy(true);
    try {
      const ok = await api.pairingRespond(pairing.pairingId, pin);
      if (!ok) {
        toast("warn", t("pairing.wrongPin"));
      }
      // On wrong PIN the backend emits a failed pairing event via the
      // responder path; the dialog auto-dismisses through the store.
    } catch (e) {
      toast("error", String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 backdrop-blur-[2px]">
      <div className="pop card w-full max-w-sm !bg-white dark:!bg-zinc-900 p-6 shadow-2xl">
        <div className="mb-1 flex items-center justify-center gap-2 text-base font-semibold">
          <KeyRound className="h-4 w-4 text-blue-500" />
          {t("pairing.enterTitle")}
        </div>
        <p className="mb-5 text-center text-xs muted">
          {t("pairing.enterHint", { name: pairing.deviceName })}
        </p>
        <input
          ref={inputRef}
          className="input text-center font-mono !text-2xl !tracking-[0.4em] tabular-nums"
          value={pin}
          inputMode="numeric"
          maxLength={6}
          placeholder="· · · · · ·"
          onChange={(e) => setPin(e.target.value.replace(/\D/g, "").slice(0, 6))}
          onKeyDown={(e) => {
            if (e.key === "Enter") void submit();
          }}
        />
        {pairing.code && (
          <div className="mt-4 text-center">
            <div className="label !mb-0.5 text-center">{t("pairing.code")}</div>
            <div className="font-mono text-sm font-bold tracking-widest">{pairing.code}</div>
            <div className="mt-1 text-[11px] muted">{t("pairing.codeHint")}</div>
          </div>
        )}
        <div className="mt-5 flex gap-2">
          <button
            className="btn-secondary flex-1"
            onClick={() => api.pairingCancel(pairing.pairingId).catch(console.error)}
          >
            {t("common.cancel")}
          </button>
          <button className="btn-primary flex-1" disabled={pin.length !== 6 || busy} onClick={submit}>
            {busy ? <Loader2 className="h-4 w-4 animate-spin" /> : t("pairing.verify")}
          </button>
        </div>
      </div>
    </div>
  );
}
