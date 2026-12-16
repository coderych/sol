export interface BackupPreview {
  token: string;
  appVersion: string;
  createdAt: number;
  files: number;
  plugins: number;
  assets: number;
}

export interface BackupStatus {
  queued: boolean;
  outcome: "pending" | "restored" | "rolledBack" | "failed" | null;
  message: string | null;
  snapshotPath: string | null;
}

export interface BackupExportResult {
  path: string;
  files: number;
  bytes: number;
}
