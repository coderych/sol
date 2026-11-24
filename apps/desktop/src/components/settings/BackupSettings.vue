<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import type { BackupPreview, BackupStatus } from "@sol/core";
import { Button } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";
import SettingsGroup from "./SettingsGroup.vue";

const { t } = useI18n();
const preview = ref<BackupPreview | null>(null);
const status = ref<BackupStatus | null>(null);
const busy = ref(false);
const error = ref<string | null>(null);
const notice = ref<string | null>(null);
let disposed = false;

async function discard(): Promise<void> {
  const current = preview.value;
  preview.value = null;
  if (current) await host.backupsDiscard(current.token);
}
async function cancelPreview(): Promise<void> {
  try {
    await discard();
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}
async function select(exporting: boolean): Promise<void> {
  busy.value = true;
  error.value = null;
  notice.value = null;
  try {
    const path = await host.backupsPick(exporting);
    if (!path || disposed) return;
    if (exporting) {
      const result = await host.backupsExport(path);
      notice.value =
        result.skippedPlugins.length > 0
          ? t("general.backupSavedSkipped", {
              path: result.path,
              count: result.skippedPlugins.length,
            })
          : t("general.backupSaved", { path: result.path });
    } else {
      await discard();
      const result = await host.backupsPrepare(path);
      if (disposed) await host.backupsDiscard(result.token);
      else preview.value = result;
    }
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = false;
  }
}
async function schedule(): Promise<void> {
  if (!preview.value) return;
  busy.value = true;
  error.value = null;
  const token = preview.value.token;
  preview.value = null;
  try {
    status.value = await host.backupsSchedule(token);
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = false;
  }
}
async function cancel(): Promise<void> {
  busy.value = true;
  error.value = null;
  try {
    status.value = await host.backupsStatus(true);
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = false;
  }
}
onMounted(async () => {
  try {
    status.value = await host.backupsStatus();
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
});
onBeforeUnmount(() => {
  disposed = true;
  void discard().catch(() => {});
});
</script>

<template>
  <SettingsGroup
    data-testid="backup-settings"
    :title="t('general.backup')"
    :description="t('general.backupHint')"
  >
    <div class="sol-settings-block space-y-3">
      <div class="flex flex-wrap gap-2">
        <Button variant="outline" size="sm" :disabled="busy" @click="select(true)">{{
          t("general.backupExport")
        }}</Button>
        <Button
          variant="outline"
          size="sm"
          :disabled="busy || status?.queued"
          @click="select(false)"
          >{{ t("general.backupSelect") }}</Button
        >
      </div>
      <div v-if="preview" class="space-y-2">
        <p class="text-sm">
          {{
            t("general.backupPreview", {
              version: preview.appVersion,
              plugins: preview.plugins,
              assets: preview.assets,
              files: preview.files,
            })
          }}
        </p>
        <p class="text-xs text-muted-foreground">
          {{ new Date(preview.createdAt).toLocaleString() }}
        </p>
        <p
          v-if="preview.skippedPlugins.length > 0"
          data-testid="backup-preview-skipped"
          class="text-xs text-amber-600"
        >
          {{
            t("general.backupPreviewSkipped", {
              count: preview.skippedPlugins.length,
              plugins: preview.skippedPlugins.join(", "),
            })
          }}
        </p>
        <p class="text-xs text-muted-foreground">{{ t("general.backupRestoreHint") }}</p>
        <div class="flex gap-2">
          <Button size="sm" :disabled="busy" @click="schedule">{{
            t("general.backupSchedule")
          }}</Button>
          <Button variant="ghost" size="sm" :disabled="busy" @click="cancelPreview">{{
            t("settings.cancel")
          }}</Button>
        </div>
      </div>
      <p v-if="status?.message" role="status" class="text-xs text-muted-foreground">
        {{ status.message }}
      </p>
      <p
        v-if="status?.outcome === 'restored' && (status.skippedPlugins?.length ?? 0) > 0"
        data-testid="backup-restored-skipped"
        role="status"
        class="text-xs text-amber-600"
      >
        {{
          t("general.backupSkipped", {
            count: status.skippedPlugins.length,
            plugins: status.skippedPlugins.join(", "),
          })
        }}
      </p>
      <p v-if="status?.snapshotPath" class="break-all text-xs text-muted-foreground">
        {{ t("general.backupSnapshot", { path: status.snapshotPath }) }}
      </p>
      <Button v-if="status?.queued" variant="outline" size="sm" :disabled="busy" @click="cancel">{{
        t("general.backupCancel")
      }}</Button>
      <p v-if="notice" role="status" class="break-all text-xs text-muted-foreground">
        {{ notice }}
      </p>
      <p v-if="error" role="alert" class="text-xs text-destructive">{{ error }}</p>
    </div>
  </SettingsGroup>
</template>
