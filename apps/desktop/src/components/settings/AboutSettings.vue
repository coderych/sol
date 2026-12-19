<script setup lang="ts">
import { onMounted, ref } from "vue";
import type { AppInfo, PerformanceMetrics } from "@sol/core";
import { Button } from "@sol/ui";
import SettingsGroup from "@/components/settings/SettingsGroup.vue";
import SettingsRow from "@/components/settings/SettingsRow.vue";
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
  <section class="flex flex-col gap-5">
    <div
      class="flex items-center gap-4 rounded-[var(--card-radius)] border border-border bg-card px-5 py-4 shadow-[var(--shadow-card)]"
    >
      <div
        class="flex size-12 shrink-0 items-center justify-center rounded-xl border border-border-subtle bg-background shadow-[var(--shadow-xs)]"
      >
        <img
          src="/app-icon.png"
          alt="Sol"
          draggable="false"
          class="size-8 object-contain dark:invert"
        />
      </div>
      <div class="min-w-0 flex-1">
        <div class="flex items-center gap-2">
          <h2 class="text-base font-semibold tracking-[-0.015em] text-foreground">Sol</h2>
          <span
            class="rounded-md border border-border-subtle bg-muted px-1.5 py-0.5 font-mono text-[11px] font-medium tabular-nums text-foreground/85"
          >
            v{{ info?.version ?? "—" }}
          </span>
        </div>
        <p class="mt-0.5 text-xs text-muted-foreground">
          {{ info?.platform ?? "—" }} · {{ t("about.licenseValue") }}
        </p>
      </div>
    </div>

    <SettingsGroup :title="t('about.title')">
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.version") }}</p>
        </template>
        <span class="font-mono text-xs tabular-nums">{{ info?.version ?? "—" }}</span>
      </SettingsRow>
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.platform") }}</p>
        </template>
        <span class="font-mono text-xs">{{ info?.platform ?? "—" }}</span>
      </SettingsRow>
      <div class="sol-settings-row flex items-center justify-between gap-4">
        <span class="shrink-0 text-sm text-muted-foreground">{{ t("about.configDir") }}</span>
        <span class="min-w-0 truncate font-mono text-xs" :title="info?.configDir">{{
          info?.configDir || "—"
        }}</span>
      </div>
      <div class="sol-settings-row flex items-center justify-between gap-4">
        <span class="shrink-0 text-sm text-muted-foreground">{{ t("about.logDir") }}</span>
        <span class="min-w-0 truncate font-mono text-xs" :title="info?.logDir">{{
          info?.logDir || "—"
        }}</span>
      </div>
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.license") }}</p>
        </template>
        <span class="text-sm">{{ t("about.licenseValue") }}</span>
      </SettingsRow>
    </SettingsGroup>

    <SettingsGroup :title="t('about.performance')">
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.coldStart") }}</p>
        </template>
        <span class="text-sm tabular-nums">{{ milliseconds(metrics?.coldStartMs) }}</span>
      </SettingsRow>
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.showLatency") }}</p>
        </template>
        <span class="text-sm tabular-nums">{{ milliseconds(metrics?.lastShowMs) }}</span>
      </SettingsRow>
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.appIndexTime") }}</p>
        </template>
        <span class="text-sm tabular-nums">{{ milliseconds(metrics?.appIndexMs) }}</span>
      </SettingsRow>
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.fileIndexTime") }}</p>
        </template>
        <span class="text-sm tabular-nums">{{ milliseconds(metrics?.fileIndexMs) }}</span>
      </SettingsRow>
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.memory") }}</p>
        </template>
        <span class="text-sm tabular-nums">{{ megabytes(metrics?.residentMemoryBytes) }}</span>
      </SettingsRow>
      <SettingsRow>
        <template #label>
          <p class="text-sm text-muted-foreground">{{ t("about.usageCount") }}</p>
        </template>
        <span class="text-sm tabular-nums">{{ metrics?.usageCount ?? "—" }}</span>
      </SettingsRow>
    </SettingsGroup>

    <div class="space-y-2 px-1 pt-1">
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
