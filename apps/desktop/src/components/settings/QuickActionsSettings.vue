<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { Plus, Trash2 } from "@lucide/vue";
import {
  canonicalAccelerator,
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
import { useI18n } from "@/composables/use-i18n";
import { host } from "@/lib/host";
import { acceleratorFromEvent, previewHotkey } from "@/lib/hotkey-recorder";

const props = defineProps<{ active: boolean; draft: SolSettings }>();
const emit = defineEmits<{ commit: [] }>();
const { t } = useI18n();

const BUILTIN_KINDS: readonly QuickActionKind[] = ["show", "settings", "toggle-display", "search"];

const recordingId = ref<string | null>(null);
const preview = ref("");
const conflicts = computed(() =>
  quickActionConflicts(props.draft.hotkey, props.draft.quickActions),
);

function addAction(): void {
  const used = new Set(
    props.draft.quickActions.map((action) => canonicalAccelerator(action.accelerator)),
  );
  const key =
    Array.from({ length: 9 }, (_, index) => `Ctrl+Alt+${index + 1}`).find(
      (candidate) => !used.has(canonicalAccelerator(candidate)),
    ) ?? `Ctrl+Alt+${Math.min(props.draft.quickActions.length + 1, 9)}`;
  props.draft.quickActions.push({
    id: `qa-${Date.now()}`,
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
    stopRecording();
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
  action.query = option.kind === "search" ? (action.query ?? "") : null;
  emit("commit");
}

function releaseListeners(): void {
  window.removeEventListener("keydown", onKeydown, true);
  window.removeEventListener("keyup", onKeyup, true);
}

function stopRecording(): void {
  if (!recordingId.value) {
    return;
  }
  recordingId.value = null;
  preview.value = "";
  releaseListeners();
  void host.hotkeySetRecording(false).catch(() => undefined);
}

function onKeyup(event: KeyboardEvent): void {
  if (!recordingId.value) {
    return;
  }
  event.preventDefault();
  event.stopImmediatePropagation();
  preview.value = previewHotkey(event);
}

function onKeydown(event: KeyboardEvent): void {
  if (!recordingId.value) {
    return;
  }
  event.preventDefault();
  event.stopImmediatePropagation();
  if (event.key === "Escape") {
    stopRecording();
    return;
  }
  preview.value = previewHotkey(event);
  const accelerator = acceleratorFromEvent(event);
  const action = props.draft.quickActions.find((item) => item.id === recordingId.value);
  if (accelerator && action) {
    action.accelerator = accelerator;
    stopRecording();
    emit("commit");
  }
}

async function startRecording(action: QuickAction): Promise<void> {
  if (recordingId.value) {
    return;
  }
  recordingId.value = action.id;
  preview.value = "";
  try {
    await host.hotkeySetRecording(true);
  } catch {
    // 注销主快捷键失败时仍由 WebView 捕获按键。
  }
  window.addEventListener("keydown", onKeydown, true);
  window.addEventListener("keyup", onKeyup, true);
}

onMounted(() => {
  window.addEventListener("blur", stopRecording);
});

watch(
  () => props.active,
  (active) => {
    if (!active) {
      stopRecording();
    }
  },
);

onBeforeUnmount(() => {
  window.removeEventListener("blur", stopRecording);
  stopRecording();
});
</script>

<template>
  <section class="space-y-3">
    <div class="flex items-center justify-between gap-3">
      <div>
        <h2 class="text-sm font-semibold">{{ t("shortcuts.quickCenter") }}</h2>
        <p class="mt-1 text-xs text-muted-foreground">{{ t("shortcuts.quickHint") }}</p>
      </div>
      <Button variant="outline" size="sm" @click="addAction">
        <Plus class="size-3.5" />
        {{ t("shortcuts.addQuick") }}
      </Button>
    </div>

    <p v-if="conflicts.length" class="text-xs text-destructive">
      {{ t("shortcuts.quick.conflict", { field: conflicts[0]!.field }) }}
    </p>

    <div class="rounded-lg border border-border">
      <Table container-class="overflow-visible" class="w-full table-fixed border-collapse text-sm">
        <colgroup>
          <col class="w-44" />
          <col />
          <col class="w-16" />
          <col class="w-14" />
        </colgroup>
        <TableHeader class="text-xs text-muted-foreground">
          <TableRow>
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
            class="border-t border-border"
          >
            <TableCell class="px-3 py-2 align-middle">
              <button
                type="button"
                class="flex h-8 w-full items-center justify-center rounded-md border border-border px-2 text-sm transition-colors"
                :class="
                  recordingId === action.id
                    ? 'border-[var(--focus-border)] bg-[var(--focus-background)]'
                    : 'hover:bg-hover-background'
                "
                :aria-label="t('shortcuts.recordAria')"
                @click="startRecording(action)"
                @blur="stopRecording"
              >
                <span class="truncate">{{
                  recordingId === action.id
                    ? preview || t("shortcuts.recording")
                    : action.accelerator
                }}</span>
              </button>
            </TableCell>
            <TableCell class="px-3 py-2 align-middle">
              <QuickActionTargetPicker
                :action="action"
                @select="(option) => applySelection(action, option)"
              />
              <Input
                v-if="action.kind === 'search'"
                :model-value="action.query ?? ''"
                maxlength="200"
                class="mt-2 h-8 w-full"
                :placeholder="t('shortcuts.quick.query')"
                @update:model-value="(value: string | number) => (action.query = String(value))"
                @change="emit('commit')"
              />
            </TableCell>
            <TableCell class="px-2 py-2 text-center align-middle">
              <Switch
                v-model="action.enabled"
                :aria-label="t('shortcuts.quick.enabled')"
                @update:model-value="emit('commit')"
              />
            </TableCell>
            <TableCell class="px-2 py-2 text-center align-middle">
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
          <TableRow v-if="draft.quickActions.length === 0">
            <TableCell
              colspan="4"
              class="border-t border-border px-3 py-4 text-center text-xs text-muted-foreground"
              >{{ t("shortcuts.quickEmpty") }}</TableCell
            >
          </TableRow>
        </TableBody>
      </Table>
    </div>
  </section>
</template>
