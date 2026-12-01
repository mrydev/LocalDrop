// Thin typed wrappers around Tauri invoke calls.

import { invoke } from "@tauri-apps/api/core";
import type {
  Config,
  DeviceView,
  HistoryEntry,
  NetworkInfoView,
  StatsView,
  TransferView,
} from "../types";

export const api = {
  getConfig: () => invoke<Config>("get_config"),
  setConfig: (config: Config) => invoke<Config>("set_config", { config }),
  getDevices: () => invoke<DeviceView[]>("get_devices"),
  addManualDevice: (host: string, port?: number) =>
    invoke<DeviceView>("add_manual_device", { host, port }),
  removeManualDevice: (host: string, port: number) =>
    invoke<boolean>("remove_manual_device", { host, port }),
  unpairDevice: (deviceId: string) => invoke<boolean>("unpair_device", { deviceId }),
  startPairing: (deviceId: string) => invoke<void>("start_pairing", { deviceId }),
  pairingRespond: (pairingId: string, pin: string) =>
    invoke<boolean>("pairing_respond", { pairingId, pin }),
  pairingCancel: (pairingId: string) => invoke<boolean>("pairing_cancel", { pairingId }),
  sendFiles: (deviceId: string, paths: string[], note?: string) =>
    invoke<string>("send_files", { deviceId, paths, note }),
  respondIncoming: (transferId: string, accepted: boolean, destination?: string) =>
    invoke<boolean>("respond_incoming", { transferId, accepted, destination }),
  pauseTransfer: (transferId: string) => invoke<boolean>("pause_transfer", { transferId }),
  resumeTransfer: (transferId: string) => invoke<boolean>("resume_transfer", { transferId }),
  cancelTransfer: (transferId: string) => invoke<boolean>("cancel_transfer", { transferId }),
  clearFinishedTransfers: () => invoke<number>("clear_finished_transfers"),
  getTransfers: () => invoke<TransferView[]>("get_transfers"),
  getHistory: () => invoke<HistoryEntry[]>("get_history"),
  clearHistory: () => invoke<void>("clear_history"),
  getStats: () => invoke<StatsView>("get_stats"),
  getNetworkInfo: () => invoke<NetworkInfoView>("get_network_info"),
  pingDevice: (deviceId: string) => invoke<number>("ping_device", { deviceId }),
  openLogsFolder: () => invoke<void>("open_logs_folder"),
  openDownloadsFolder: () => invoke<void>("open_downloads_folder"),
  openPath: (path: string) => invoke<void>("open_path", { path }),
  getVersion: () => invoke<string>("get_version"),
};
