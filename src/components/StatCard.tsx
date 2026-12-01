import type { ReactNode } from "react";

export function StatCard({
  icon,
  label,
  value,
  sub,
  accent,
}: {
  icon: ReactNode;
  label: string;
  value: string;
  sub?: string;
  accent?: "blue" | "green" | "violet" | "amber";
}) {
  const accents: Record<string, string> = {
    blue: "from-blue-500/15 to-blue-600/5 text-blue-600 dark:text-blue-400",
    green: "from-emerald-500/15 to-emerald-600/5 text-emerald-600 dark:text-emerald-400",
    violet: "from-violet-500/15 to-violet-600/5 text-violet-600 dark:text-violet-400",
    amber: "from-amber-500/15 to-amber-600/5 text-amber-600 dark:text-amber-400",
  };
  return (
    <div className="card card-hover flex items-center gap-4 p-4">
      <div
        className={`flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-gradient-to-br ${
          accents[accent ?? "blue"]
        }`}
      >
        {icon}
      </div>
      <div className="min-w-0">
        <div className="truncate text-[11px] font-semibold uppercase tracking-wide muted">
          {label}
        </div>
        <div className="truncate text-lg font-bold tracking-tight">{value}</div>
        {sub && <div className="truncate text-xs muted">{sub}</div>}
      </div>
    </div>
  );
}
