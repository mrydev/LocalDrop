// View models shared with the Rust backend.

export interface DeviceView {
  id: string;
  name: string;
  platform: string;
  version: string;
  addresses: string[];
  trusted: boolean;
  online: boolean;
  manual: boolean;
  lastSeen: number;
}

export interface FileProgressView {
  id: number;
  name: string;
  size: number;
  transferred: number;
  status: string; // pending | active | done | failed | skipped
}

export interface TransferView {
  id: string;
  direction: "in" | "out";
  peerId: string;
  peerName: string;
  files: FileProgressView[];
  totalSize: number;
  totalTransferred: number;
  status: string;
  speed: number;
  avgSpeed: number;
  etaSecs: number;
  startedAt: number;
  finishedAt: number | null;
  destination: string | null;
  note: string | null;
  error: string | null;
}

export interface IncomingRequestView {
  transferId: string;
  peerId: string;
  peerName: string;
  files: { name: string; size: number }[];
  totalSize: number;
  totalCount: number;
  note: string | null;
  expiresAt: number;
}

export interface PairingEventView {
  pairingId: string;
  phase: "show-pin" | "enter-pin" | "success" | "failed" | "cancelled";
  deviceId: string;
  deviceName: string;
  pin: string | null;
  code: string | null;
  error: string | null;
}

export interface StatsView {
  totalSent: number;
  totalReceived: number;
  sendSpeed: number;
  recvSpeed: number;
  uptimeSecs: number;
  port: number;
  serverRunning: boolean;
  discoveryRunning: boolean;
  mdnsRunning: boolean;
}

export interface TrustedDevice {
  fingerprint: string;
  name: string;
  platform: string;
  addedAt: number;
}

export interface ManualDevice {
  host: string;
  port: number;
  name: string | null;
  fingerprint: string | null;
}

export interface Config {
  deviceName: string;
  downloadDir: string;
  lastDestination: string | null;
  rememberLastDestination: boolean;
  language: "en" | "tr";
  theme: "system" | "light" | "dark";
  autoAcceptTrusted: boolean;
  speedLimitMbps: number;
  port: number;
  startWithWindows: boolean;
  closeToTray: boolean;
  notificationsEnabled: boolean;
  debugLogs: boolean;
  trustedDevices: TrustedDevice[];
  manualDevices: ManualDevice[];
}

export interface HistoryEntry {
  id: string;
  direction: "in" | "out";
  peerId: string;
  peerName: string;
  files: { name: string; size: number }[];
  totalSize: number;
  totalCount: number;
  status: string;
  startedAt: number;
  finishedAt: number;
  error: string | null;
}

export interface NetworkInfoView {
  hostname: string;
  deviceId: string;
  interfaces: { name: string; ip: string; netmask: string; broadcast: string }[];
  port: number;
  serverRunning: boolean;
  mdnsRunning: boolean;
  trustedCount: number;
}

export type AppEvent =
  | { kind: "devices"; devices: DeviceView[] }
  | { kind: "transfer"; transfer: TransferView }
  | { kind: "incoming-request"; request: IncomingRequestView }
  | { kind: "incoming-resolved"; transferId: string; accepted: boolean }
  | { kind: "pairing"; pairing: PairingEventView }
  | { kind: "stats"; stats: StatsView }
  | { kind: "toast"; level: string; message: string }
  | { kind: "notify"; title: string; body: string };

export interface Toast {
  id: number;
  level: "info" | "success" | "warn" | "error";
  message: string;
}

export type PageId =
  | "dashboard"
  | "devices"
  | "send"
  | "incoming"
  | "history"
  | "settings";

export interface StagedFile {
  path: string;
  name: string;
  size: number;
  isDir: boolean;
}
