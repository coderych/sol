export interface BackupPreview {
  token: string;
  appVersion: string;
  createdAt: number;
  files: number;
  plugins: number;
  assets: number;
  skippedPlugins: string[];
}

export interface BackupStatus {
  queued: boolean;
  outcome: "pending" | "restored" | "rolledBack" | "failed" | null;
  message: string | null;
  snapshotPath: string | null;
  skippedPlugins: string[];
}

export interface BackupExportResult {
  path: string;
  files: number;
  bytes: number;
  skippedPlugins: string[];
}
