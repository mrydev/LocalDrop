import type { DeviceView } from "../types";

export function DeviceAvatar({ device, size = 40 }: { device: DeviceView; size?: number }) {
  const letter = (device.name || "?").trim().charAt(0).toUpperCase() || "?";
  const hues = [212, 262, 12, 152, 322, 182];
  let hash = 0;
  for (let i = 0; i < device.id.length; i++) {
    hash = (hash * 31 + device.id.charCodeAt(i)) >>> 0;
  }
  const hue = hues[hash % hues.length];
  return (
    <div
      className="flex shrink-0 items-center justify-center rounded-xl font-bold text-white shadow-sm"
      style={{
        width: size,
        height: size,
        fontSize: size * 0.42,
        background: `linear-gradient(135deg, hsl(${hue} 80% 55%), hsl(${(hue + 30) % 360} 75% 45%))`,
      }}
    >
      {letter}
    </div>
  );
}
