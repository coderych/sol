<script setup lang="ts">
import { computed, ref } from "vue";
import { PhPlus as Plus, PhTrash as Trash2 } from "@phosphor-icons/vue";
import {
  canonicalAccelerator,
  isPluginCommandId,
  quickActionConflicts,
  type QuickAction,
  type QuickActionKind,
  type SolSettings,
} from "@sol/core";
import {
  Button,
  Input,
  Switch,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@sol/ui";
import QuickActionTargetPicker from "@/components/settings/QuickActionTargetPicker.vue";
import SettingsGroup from "@/components/settings/SettingsGroup.vue";
import { useI18n } from "@/composables/use-i18n";
import { useHotkeyRecording } from "@/composables/use-hotkey-recording";
import { formatAcceleratorDisplay } from "@/lib/hotkey-recorder";

const props = defineProps<{ active: boolean; draft: SolSettings }>();
const emit = defineEmits<{ commit: [] }>();
const { t } = useI18n();

const BUILTIN_KINDS: readonly QuickActionKind[] = ["show", "settings", "toggle-display", "search"];

const recordingId = ref<string | null>(null);
const recorder = useHotkeyRecording(
  () => props.active,
  (accelerator) => {
    const action = props.draft.quickActions.find((item) => item.id === recordingId.value);
    if (action) {
      action.accelerator = accelerator;
      emit("commit");
    }
  },
);
const { recording, preview, error: recordingError } = recorder;
const MAX_QUICK_ACTIONS = 12;
const conflicts = computed(() =>
  quickActionConflicts(props.draft.hotkey, props.draft.quickActions),
);
const conflictMessage = computed(() => {
  const issue = conflicts.value[0];
  if (!issue) return null;
  const match = /^quickActions\.(\d+)\.(.+)$/.exec(issue.field);
  if (!match) return issue.message;
  const index = Number(match[1]);
  const action = props.draft.quickActions[index];
  const label = action?.title?.trim() || action?.accelerator || `#${index + 1}`;
  return t("shortcuts.quick.conflict", { field: `${label} (${issue.message})` });
});

function addAction(): void {
  if (props.draft.quickActions.length >= MAX_QUICK_ACTIONS) return;
  const used = new Set([
    canonicalAccelerator(props.draft.hotkey),
    ...props.draft.quickActions.map((action) => canonicalAccelerator(action.accelerator)),
  ]);
  const candidates = [
    ...Array.from({ length: 9 }, (_, index) => `Ctrl+Alt+${index + 1}`),
    ...Array.from({ length: 9 }, (_, index) => `Ctrl+Shift+${index + 1}`),
  ];
  const key =
    candidates.find((candidate) => !used.has(canonicalAccelerator(candidate))) ??
    `Ctrl+Alt+${Math.min(props.draft.quickActions.length + 1, 9)}`;
  props.draft.quickActions.push({
    id: `qa-${crypto.randomUUID()}`,
    accelerator: key,
    kind: "show",
    commandId: null,
    query: null,
    target: null,
    title: null,
    enabled: true,
  });
  emit("commit");
}

function removeAction(id: string): void {
  props.draft.quickActions = props.draft.quickActions.filter((action) => action.id !== id);
  if (recordingId.value === id) {
    recorder.stop();
  }
  emit("commit");
}

function applySelection(
  action: QuickAction,
  option: { kind: QuickActionKind; target: string | null; title: string },
): void {
  const builtin = BUILTIN_KINDS.includes(option.kind);
  action.kind = option.kind;
  action.commandId = option.kind === "command" ? option.target : null;
  action.target =
    option.kind === "app" || option.kind === "file" || option.kind === "directory"
      ? option.target
      : null;
  action.title = builtin ? null : option.title;
  const command = option.kind === "command" && isPluginCommandId(option.target ?? "");
  action.query = option.kind === "search" || command ? (action.query ?? "") : null;
  emit("commit");
}

function startRecording(action: QuickAction): void {
  if (recording.value) return;
  recordingId.value = action.id;
  void recorder.start();
}
</script>

<template>
  <div class="flex flex-col gap-2">
    <SettingsGroup :title="t('shortcuts.quickCenter')">
      <div
        v-if="recordingError || conflicts.length"
        class="sol-settings-block space-y-1 text-xs text-destructive"
      >
        <p v-if="recordingError" role="alert">{{ recordingError }}</p>
        <p v-if="conflictMessage">
          {{ conflictMessage }}
        </p>
      </div>

      <div class="py-1">
        <Table
          container-class="overflow-visible"
          class="w-full table-fixed border-collapse text-sm"
        >
          <colgroup>
            <col class="w-44" />
            <col />
            <col class="w-16" />
            <col class="w-14" />
          </colgroup>
          <TableHeader class="text-xs text-muted-foreground">
            <TableRow class="border-b border-border hover:bg-transparent">
              <TableHead scope="col" class="px-3 py-2 text-left font-medium">{{
                t("shortcuts.quick.accelerator")
              }}</TableHead>
              <TableHead scope="col" class="px-3 py-2 text-left font-medium">{{
                t("shortcuts.quickTarget")
              }}</TableHead>
              <TableHead scope="col" class="px-2 py-2 text-center font-medium">{{
                t("shortcuts.quick.enabled")
              }}</TableHead>
              <TableHead scope="col" class="px-2 py-2 text-center font-medium">{{
                t("shortcuts.quick.operations")
              }}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="action in draft.quickActions"
              :key="action.id"
              class="border-b border-border last:border-b-0 hover:bg-transparent"
            >
              <TableCell class="px-3 py-3 align-middle">
                <button
                  type="button"
                  class="flex h-8 w-full items-center justify-center rounded-md border border-border px-2 text-sm"
                  :class="
                    recording && recordingId === action.id
                      ? 'border-[var(--focus-border)] bg-[var(--focus-background)]'
                      : 'hover:bg-hover-background'
                  "
                  :aria-label="t('shortcuts.recordAria')"
                  @click="startRecording(action)"
                  @blur="recorder.stop()"
                >
                  <span class="truncate">{{
                    recording && recordingId === action.id
                      ? preview || t("shortcuts.recording")
                      : formatAcceleratorDisplay(action.accelerator)
                  }}</span>
                </button>
              </TableCell>
              <TableCell class="px-3 py-3 align-middle">
                <QuickActionTargetPicker
                  :action="action"
                  @select="(option) => applySelection(action, option)"
                />
                <Input
                  v-if="
                    action.kind === 'search' ||
                    (action.kind === 'command' && isPluginCommandId(action.commandId ?? ''))
                  "
                  :model-value="action.query ?? ''"
                  maxlength="200"
                  class="mt-2 h-8 w-full"
                  :placeholder="t('shortcuts.quick.query')"
                  @update:model-value="(value: string | number) => (action.query = String(value))"
                  @change="emit('commit')"
                />
              </TableCell>
              <TableCell class="px-2 py-3 text-center align-middle">
                <Switch
                  v-model="action.enabled"
                  :aria-label="t('shortcuts.quick.enabled')"
                  @update:model-value="emit('commit')"
                />
              </TableCell>
              <TableCell class="px-2 py-3 text-center align-middle">
                <button
                  type="button"
                  class="rounded-md p-1 text-muted-foreground hover:bg-hover-background hover:text-foreground focus-visible:bg-muted"
                  :aria-label="t('shortcuts.removeQuick')"
                  @click="removeAction(action.id)"
                >
                  <Trash2 class="size-4" />
                </button>
              </TableCell>
            </TableRow>
            <TableRow v-if="draft.quickActions.length === 0" class="border-0 hover:bg-transparent">
              <TableCell colspan="4" class="px-3 py-4 text-center text-xs text-muted-foreground">{{
                t("shortcuts.quickEmpty")
              }}</TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </div>
    </SettingsGroup>
    <div class="flex justify-start">
      <Button
        variant="outline"
        size="sm"
        :disabled="draft.quickActions.length >= MAX_QUICK_ACTIONS"
        @click="addAction"
      >
        <Plus class="size-3.5" />
        {{ t("shortcuts.addQuick") }}
      </Button>
    </div>
  </div>
</template>
