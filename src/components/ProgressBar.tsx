import { percent } from "../lib/format";

export function ProgressBar({
  done,
  total,
  status,
}: {
  done: number;
  total: number;
  status?: string;
}) {
  const p = percent(done, total);
  let cls = "progress-fill";
  if (status === "completed") cls += " progress-fill-done";
  else if (status === "paused") cls += " progress-fill-paused";
  else if (status === "failed" || status === "rejected" || status === "cancelled")
    cls += " progress-fill-error";
  return (
    <div className="progress-track">
      <div className={cls} style={{ width: `${p}%` }} />
    </div>
  );
}
