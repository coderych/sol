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
  Kbd,
} from "@sol/ui";
import QuickActionsSettings from "@/components/settings/QuickActionsSettings.vue";
import SettingsGroup from "@/components/settings/SettingsGroup.vue";
import SettingsRow from "@/components/settings/SettingsRow.vue";
import { useI18n } from "@/composables/use-i18n";
import { useHotkeyRecording } from "@/composables/use-hotkey-recording";
import { formatAcceleratorDisplay } from "@/lib/hotkey-recorder";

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
    <SettingsGroup :title="t('shortcuts.title')">
      <SettingsRow :label="t('shortcuts.main')">
        <span class="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
          <span
            class="size-1.5 rounded-full"
            :class="
              status?.registered && status.accelerator === draft.hotkey
                ? 'bg-emerald-500'
                : 'bg-muted-foreground/45'
            "
            aria-hidden="true"
          />
          <span
            :class="
              status?.registered && status.accelerator === draft.hotkey
                ? 'text-foreground/85'
                : 'text-muted-foreground'
            "
          >
            {{
              status?.registered && status.accelerator === draft.hotkey
                ? t("shortcuts.registered")
                : t("shortcuts.unregistered")
            }}
          </span>
        </span>
        <button
          type="button"
          class="flex h-8 min-w-44 items-center justify-center gap-1 rounded-lg border px-2.5 text-sm shadow-[var(--shadow-xs)] transition-[border-color,background-color,box-shadow] duration-[110ms]"
          :class="
            recording
              ? 'border-focus-border bg-focus-background text-foreground shadow-[0_0_0_2px_var(--focus-background)]'
              : 'border-border bg-background/60 text-foreground hover:bg-hover-background'
          "
          :aria-label="t('shortcuts.recordAria')"
          @click="startRecording"
          @blur="stopRecording"
        >
          <span v-if="recording" class="truncate text-xs font-medium text-foreground">
            {{ preview || t("shortcuts.recording") }}
          </span>
          <span v-else class="inline-flex items-center gap-1">
            <Kbd
              v-for="part in formatAcceleratorDisplay(draft.hotkey)
                .split('+')
                .map((s) => s.trim())
                .filter(Boolean)"
              :key="part"
              size="sm"
              >{{ part }}</Kbd
            >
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

    <div class="flex items-center justify-end px-1 pt-1">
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
