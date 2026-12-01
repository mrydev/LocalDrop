import type { ReactNode } from "react";

export function EmptyState({
  icon,
  title,
  hint,
  action,
}: {
  icon: ReactNode;
  title: string;
  hint?: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center gap-3 py-12 text-center">
      <div className="flex h-14 w-14 items-center justify-center rounded-2xl bg-zinc-100 dark:bg-zinc-800/70 text-zinc-400">
        {icon}
      </div>
      <div className="text-sm font-semibold muted">{title}</div>
      {hint && <div className="max-w-sm text-xs muted">{hint}</div>}
      {action}
    </div>
  );
}
