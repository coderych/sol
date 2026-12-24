import type { HostErrorPayload } from "@sol/core";

export type WorkspaceArea = "preferences" | "installations" | "options" | "entries" | "clipboard";

export interface WorkspaceDecision {
  scope?: string;
  area: WorkspaceArea;
  key: string[];
  revision: number;
  deviceStamp: string;
  choice: "device" | "cloud";
}

export interface WorkspaceIssue extends Omit<WorkspaceDecision, "choice"> {
  scope: string;
  kind: "conflict" | "review_plugin" | "cannot_apply" | "clipboard_quota" | "attachment_too_large";
  deviceSummary: string;
  cloudSummary: string;
  hasPackage: boolean;
}

export type WorkspaceLogin = { method: "github"; attempt: string };

export interface WorkspaceStatus {
  configured: boolean;
  account: { id: string; email: string | null } | null;
  enabled: boolean;
  auto: boolean;
  clipboardFiles: boolean;
  scopes: WorkspaceArea[];
  running: boolean;
  lastSyncAt: number | null;
  issues: WorkspaceIssue[];
  issueCount: number;
  pending: boolean;
  pendingAreas: WorkspaceArea[];
  error: HostErrorPayload | null;
}

export interface WorkspaceDevice {
  id: string;
  name: string;
  platform: string;
  version: string;
  current: boolean;
  lastSeenAt: number;
}

export interface WorkspaceUsage {
  payloadBytes: number;
  imageBytes: number;
  fileBytes: number;
  attachmentQuota: number;
  packageBytes: number;
  recordCount: number;
  clipboardItems: number;
  deviceRecordCount: number;
  imageLimit: number | null;
  packageLimit: number | null;
}

export interface WorkspaceOverview {
  devices: WorkspaceDevice[];
  usage: WorkspaceUsage;
}

export interface AdoptDeviceResult {
  ok: boolean;
  seq: number;
  copiedCount: number;
}

export interface WorkspaceChange {
  enabled?: boolean;
  auto?: boolean;
  clipboardFiles?: boolean;
  scope?: { area: WorkspaceArea; enabled: boolean };
}

export function workspaceStateKey(status: WorkspaceStatus) {
  if (!status.scopes.length) return "workspace.noScopes";
  if (status.running) return "workspace.running";
  if (status.error) return "workspace.syncError";
  if (status.issueCount || status.pending) return "workspace.needsAttention";
  return status.enabled && status.auto ? "workspace.syncOn" : "workspace.syncManual";
}

export function workspaceStateColor(status: WorkspaceStatus): string {
  const colors = {
    "workspace.syncManual": "text-muted-foreground",
    "workspace.noScopes": "text-amber-700 dark:text-amber-400",
    "workspace.running": "text-blue-600 dark:text-blue-400",
    "workspace.syncError": "text-destructive",
    "workspace.needsAttention": "text-amber-700 dark:text-amber-400",
    "workspace.syncOn": "text-emerald-700 dark:text-emerald-400",
  };
  return colors[workspaceStateKey(status)];
}
