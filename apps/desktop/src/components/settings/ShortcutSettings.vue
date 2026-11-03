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
  <section class="space-y-4">
    <div>
      <h2 class="text-sm font-semibold">{{ t("shortcuts.title") }}</h2>
      <div class="mt-3 space-y-2 rounded-lg border border-border px-3 py-3">
        <div class="flex items-center justify-between gap-4">
          <span class="text-sm">{{ t("shortcuts.main") }}</span>
          <div class="flex items-center gap-2">
            <span
              class="rounded-full border border-border px-2 py-0.5 text-[11px]"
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
              class="flex h-8 w-48 items-center justify-center rounded-lg border border-border px-2.5 text-sm transition-colors"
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
          </div>
        </div>
        <p class="text-xs text-muted-foreground">{{ t("shortcuts.hint") }}</p>
        <p v-if="recordingError" role="alert" class="text-xs text-destructive">
          {{ recordingError }}
        </p>
        <p v-if="status?.error" class="text-xs text-destructive">{{ status.error }}</p>
        <p v-if="mainConflict" class="text-xs text-destructive">
          {{
            t("shortcuts.mainConflict", {
              name: mainConflict.title || mainConflict.accelerator,
            })
          }}
        </p>
      </div>
    </div>

    <QuickActionsSettings :active="active" :draft="draft" @commit="emit('commit')" />

    <div class="flex justify-end">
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
