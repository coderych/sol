<script setup lang="ts">
import { onMounted, ref } from "vue";
import type { AppInfo, PerformanceMetrics } from "@sol/core";
import { Button } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";

const { t } = useI18n();
const info = ref<AppInfo | null>(null);
const metrics = ref<PerformanceMetrics | null>(null);
const loadError = ref<string | null>(null);
const exporting = ref(false);
const exportError = ref<string | null>(null);
const exportedPath = ref<string | null>(null);

function milliseconds(value: number | null | undefined): string {
  return value === null || value === undefined ? t("about.notMeasured") : `${value} ms`;
}

function megabytes(value: number | null | undefined): string {
  return value === null || value === undefined
    ? t("about.notMeasured")
    : `${(value / 1024 / 1024).toFixed(1)} MB`;
}

async function loadInfo(): Promise<void> {
  loadError.value = null;
  try {
    const [appInfo, performance] = await Promise.all([host.appInfo(), host.performanceMetrics()]);
    info.value = appInfo;
    metrics.value = performance;
  } catch (cause) {
    loadError.value = asHostError(cause).message;
  }
}

async function exportLogs(): Promise<void> {
  exporting.value = true;
  exportError.value = null;
  exportedPath.value = null;
  try {
    const result = await host.diagnosticsExport();
    exportedPath.value = result.path;
  } catch (cause) {
    exportError.value = asHostError(cause).message;
  } finally {
    exporting.value = false;
  }
}

onMounted(loadInfo);
</script>

<template>
  <section class="space-y-6">
    <div>
      <h2 class="text-sm font-semibold">{{ t("about.title") }}</h2>
      <p class="mt-2 text-sm text-muted-foreground">{{ t("about.description") }}</p>
    </div>

    <div class="divide-y divide-border rounded-lg border border-border">
      <div class="flex items-center justify-between gap-4 px-3 py-2.5">
        <span class="text-sm text-muted-foreground">{{ t("about.version") }}</span>
        <span class="text-sm">{{ info?.version ?? "—" }}</span>
      </div>
      <div class="flex items-center justify-between gap-4 px-3 py-2.5">
        <span class="text-sm text-muted-foreground">{{ t("about.platform") }}</span>
        <span class="text-sm">{{ info?.platform ?? "—" }}</span>
      </div>
      <div class="flex items-center justify-between gap-4 px-3 py-2.5">
        <span class="shrink-0 text-sm text-muted-foreground">{{ t("about.configDir") }}</span>
        <span class="truncate text-xs" :title="info?.configDir">{{ info?.configDir || "—" }}</span>
      </div>
      <div class="flex items-center justify-between gap-4 px-3 py-2.5">
        <span class="shrink-0 text-sm text-muted-foreground">{{ t("about.logDir") }}</span>
        <span class="truncate text-xs" :title="info?.logDir">{{ info?.logDir || "—" }}</span>
      </div>
      <div class="flex items-center justify-between gap-4 px-3 py-2.5">
        <span class="text-sm text-muted-foreground">{{ t("about.license") }}</span>
        <span class="text-sm">{{ t("about.licenseValue") }}</span>
      </div>
    </div>

    <div>
      <h2 class="text-sm font-semibold">{{ t("about.performance") }}</h2>
      <p class="mt-1 text-xs text-muted-foreground">{{ t("about.performanceHint") }}</p>
      <div class="mt-3 grid grid-cols-2 gap-2">
        <div class="rounded-lg border border-border px-3 py-2">
          <p class="text-xs text-muted-foreground">{{ t("about.coldStart") }}</p>
          <p class="mt-0.5 text-sm">{{ milliseconds(metrics?.coldStartMs) }}</p>
        </div>
        <div class="rounded-lg border border-border px-3 py-2">
          <p class="text-xs text-muted-foreground">{{ t("about.showLatency") }}</p>
          <p class="mt-0.5 text-sm">{{ milliseconds(metrics?.lastShowMs) }}</p>
        </div>
        <div class="rounded-lg border border-border px-3 py-2">
          <p class="text-xs text-muted-foreground">{{ t("about.appIndexTime") }}</p>
          <p class="mt-0.5 text-sm">{{ milliseconds(metrics?.appIndexMs) }}</p>
        </div>
        <div class="rounded-lg border border-border px-3 py-2">
          <p class="text-xs text-muted-foreground">{{ t("about.fileIndexTime") }}</p>
          <p class="mt-0.5 text-sm">{{ milliseconds(metrics?.fileIndexMs) }}</p>
        </div>
        <div class="rounded-lg border border-border px-3 py-2">
          <p class="text-xs text-muted-foreground">{{ t("about.memory") }}</p>
          <p class="mt-0.5 text-sm">{{ megabytes(metrics?.residentMemoryBytes) }}</p>
        </div>
        <div class="rounded-lg border border-border px-3 py-2">
          <p class="text-xs text-muted-foreground">{{ t("about.usageCount") }}</p>
          <p class="mt-0.5 text-sm">{{ metrics?.usageCount ?? "—" }}</p>
        </div>
      </div>
    </div>

    <div class="space-y-2">
      <div class="flex items-center justify-between gap-4">
        <p class="text-xs text-muted-foreground">{{ t("about.privacy") }}</p>
        <Button variant="outline" size="sm" :disabled="exporting" @click="exportLogs">
          {{ exporting ? t("about.exporting") : t("about.exportLogs") }}
        </Button>
      </div>
      <p v-if="exportedPath" class="break-all text-xs text-muted-foreground" :title="exportedPath">
        {{ t("about.exported", { path: exportedPath }) }}
      </p>
      <p v-if="exportError" class="text-xs text-destructive">
        {{ t("about.exportFailed", { message: exportError }) }}
      </p>
      <p v-if="loadError" class="text-xs text-destructive">
        {{ t("settings.loadFailed", { message: loadError }) }}
      </p>
    </div>
  </section>
</template>
