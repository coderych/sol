<script setup lang="ts">
import { computed } from "vue";
import { canonicalAccelerator, type HotkeyStatus, type SolSettings } from "@sol/core";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
  Button,
} from "@sol/ui";
import QuickActionsSettings from "@/components/settings/QuickActionsSettings.vue";
import SettingsGroup from "@/components/settings/SettingsGroup.vue";
import SettingsRow from "@/components/settings/SettingsRow.vue";
import { useI18n } from "@/composables/use-i18n";
import { useHotkeyRecording } from "@/composables/use-hotkey-recording";

const props = defineProps<{ active: boolean; draft: SolSettings; status: HotkeyStatus | null }>();
const emit = defineEmits<{ reset: []; commit: [] }>();
const { t } = useI18n();

const {
  recording,
  preview,
  error: recordingError,
  start: startRecording,
  stop: stopRecording,
} = useHotkeyRecording(
  () => props.active,
  (accelerator) => {
    props.draft.hotkey = accelerator;
    emit("commit");
  },
);
const mainConflict = computed(() =>
  props.draft.quickActions.find(
    (action) =>
      action.enabled &&
      canonicalAccelerator(action.accelerator) === canonicalAccelerator(props.draft.hotkey),
  ),
);
</script>

<template>
  <section class="flex flex-col gap-5">
    <SettingsGroup :title="t('shortcuts.title')" :description="t('shortcuts.hint')">
      <SettingsRow :label="t('shortcuts.main')">
        <span
          class="text-xs"
          :class="
            status?.registered && status.accelerator === draft.hotkey
              ? 'text-foreground'
              : 'text-muted-foreground'
          "
        >
          {{
            status?.registered && status.accelerator === draft.hotkey
              ? t("shortcuts.registered")
              : t("shortcuts.unregistered")
          }}
        </span>
        <button
          type="button"
          class="flex h-8 w-48 items-center justify-center rounded-md border border-border px-2.5 text-sm transition-colors"
          :class="
            recording
              ? 'border-[var(--focus-border)] bg-[var(--focus-background)] text-foreground'
              : 'bg-transparent text-foreground hover:bg-hover-background'
          "
          :aria-label="t('shortcuts.recordAria')"
          @click="startRecording"
          @blur="stopRecording"
        >
          <span class="truncate">
            {{ recording ? preview || t("shortcuts.recording") : draft.hotkey }}
          </span>
        </button>
      </SettingsRow>

      <div
        v-if="recordingError || status?.error || mainConflict"
        class="sol-settings-block space-y-1 text-xs text-destructive"
      >
        <p v-if="recordingError" role="alert">{{ recordingError }}</p>
        <p v-if="status?.error">{{ status.error }}</p>
        <p v-if="mainConflict">
          {{
            t("shortcuts.mainConflict", {
              name: mainConflict.title || mainConflict.accelerator,
            })
          }}
        </p>
      </div>
    </SettingsGroup>

    <QuickActionsSettings :active="active" :draft="draft" @commit="emit('commit')" />

    <div class="flex items-center justify-between gap-4 px-1 pt-1">
      <p class="text-xs text-muted-foreground">{{ t("settings.resetDescription") }}</p>
      <AlertDialog>
        <AlertDialogTrigger as-child>
          <Button variant="ghost" size="sm">{{ t("shortcuts.reset") }}</Button>
        </AlertDialogTrigger>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{{ t("settings.resetTitle") }}</AlertDialogTitle>
            <AlertDialogDescription>{{ t("settings.resetDescription") }}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{{ t("settings.cancel") }}</AlertDialogCancel>
            <AlertDialogAction @click="emit('reset')">
              {{ t("settings.confirmReset") }}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  </section>
</template>
