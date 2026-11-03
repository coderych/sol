<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  searchColumnar,
  type AppEntry,
  type FileSearchHit,
  type QuickAction,
  type QuickActionKind,
  type UsageRecord,
} from "@sol/core";
import { Input, ScrollArea } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { host } from "@/lib/host";
import { hostCommandDescriptors } from "@/lib/host-commands";

interface ActionOption {
  kind: QuickActionKind;
  target: string | null;
  title: string;
  subtitle: string | null;
}

const BUILTINS: readonly QuickActionKind[] = ["show", "settings", "toggle-display", "search"];

const props = defineProps<{ action: QuickAction }>();
const emit = defineEmits<{ select: [option: ActionOption] }>();
const { t } = useI18n();

const input = ref<InstanceType<typeof Input> | null>(null);
const open = ref(false);
const query = ref("");
const apps = ref<AppEntry[]>([]);
const files = ref<FileSearchHit[]>([]);
const usage = ref<UsageRecord[]>([]);
const filesLoading = ref(false);
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let closeTimer: ReturnType<typeof setTimeout> | undefined;

const selectedLabel = computed(() => {
  if (BUILTINS.includes(props.action.kind)) {
    return t(`shortcuts.quick.${props.action.kind}`);
  }
  return (
    props.action.title?.trim() ||
    props.action.target ||
    props.action.commandId ||
    t("shortcuts.quick.pickTarget")
  );
});
const options = computed<ActionOption[]>(() => {
  const text = query.value.trim();
  const commandDescriptors = hostCommandDescriptors(t);
  const builtins: ActionOption[] = text
    ? []
    : BUILTINS.map((kind) => ({
        kind,
        target: null,
        title: t(`shortcuts.quick.${kind}`),
        subtitle: null,
      }));
  const outcome = searchColumnar({
    query: text,
    apps: apps.value,
    files: text ? files.value : [],
    commands: commandDescriptors,
    usage: usage.value,
    capsule: null,
    limit: 20,
  });
  const results: ActionOption[] = [];
  for (const result of outcome.results) {
    if (result.kind === "app") {
      if (!result.appId) {
        continue;
      }
      results.push({
        kind: "app",
        target: result.appId,
        title: result.title,
        subtitle: result.subtitle,
      });
    } else if (result.kind === "command" && result.commandId) {
      results.push({
        kind: "command",
        target: result.commandId,
        title: result.title,
        subtitle: result.subtitle,
      });
    } else if (result.kind === "file" || result.kind === "directory") {
      results.push({
        kind: result.kind,
        target: result.target,
        title: result.title,
        subtitle: result.subtitle,
      });
    }
  }
  if (!text && results.length === 0) {
    results.push(
      ...apps.value.slice(0, 10).map((app) => ({
        kind: "app" as const,
        target: app.id,
        title: app.name,
        subtitle: app.target,
      })),
    );
  }
  const seen = new Set<string>();
  return [...builtins, ...results]
    .filter((option) => {
      const key = `${option.kind}:${option.target ?? ""}`;
      if (seen.has(key)) {
        return false;
      }
      seen.add(key);
      return true;
    })
    .slice(0, 20);
});
const optionsHeight = computed(() => Math.min(240, Math.max(60, options.value.length * 48 + 8)));

function kindLabel(kind: QuickActionKind): string {
  return t(`shortcuts.quick.${kind}`);
}

function focusInput(): void {
  void nextTick(() => {
    const element = input.value?.$el as HTMLInputElement | undefined;
    element?.focus();
  });
}

function close(): void {
  open.value = false;
  query.value = "";
}

function openDropdown(): void {
  clearTimeout(closeTimer);
  open.value = true;
}

function scheduleClose(): void {
  clearTimeout(closeTimer);
  closeTimer = setTimeout(() => {
    const text = query.value.trim();
    const exact = text ? options.value.find((option) => option.title === text) : null;
    if (exact) {
      choose(exact);
      return;
    }
    close();
  }, 120);
}

function choose(option: ActionOption): void {
  emit("select", option);
  close();
  focusInput();
}

watch(query, (value) => {
  clearTimeout(searchTimer);
  const text = value.trim();
  if (text.length === 0) {
    files.value = [];
    filesLoading.value = false;
    return;
  }
  filesLoading.value = true;
  searchTimer = setTimeout(async () => {
    try {
      files.value = await host.filesSearch(text, 20);
    } catch {
      files.value = [];
    } finally {
      filesLoading.value = false;
    }
  }, 120);
});

onMounted(async () => {
  try {
    apps.value = (await host.appsList()).apps;
    usage.value = await host.usageList(80);
  } catch {
    apps.value = [];
    usage.value = [];
  }
});

onBeforeUnmount(() => {
  clearTimeout(searchTimer);
  clearTimeout(closeTimer);
});
</script>

<template>
  <div class="relative w-full min-w-0">
    <Input
      ref="input"
      v-model="query"
      class="pr-10"
      :placeholder="selectedLabel"
      :aria-label="t('shortcuts.quick.targetSearch')"
      @focus="openDropdown"
      @blur="scheduleClose"
      @keydown.esc.stop.prevent="close"
      @keydown.enter.prevent="options[0] && choose(options[0])"
    />
    <span
      v-if="!BUILTINS.includes(props.action.kind)"
      class="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 text-[10px] text-muted-foreground"
    >
      {{ kindLabel(props.action.kind) }}
    </span>

    <div
      v-if="open"
      class="absolute left-0 top-9 z-30 w-full overflow-hidden rounded-lg border border-border bg-card"
      @mousedown.prevent
    >
      <ScrollArea type="auto" :style="{ height: `${optionsHeight}px` }">
        <div class="py-2 pl-2 pr-1" role="listbox" data-slot="quick-action-options">
          <button
            v-for="option in options"
            :key="`${option.kind}:${option.target ?? ''}`"
            type="button"
            role="option"
            class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm hover:bg-hover-background focus-visible:bg-muted"
            @mousedown.prevent="choose(option)"
          >
            <span class="min-w-0 flex-1">
              <span class="block truncate">{{ option.title }}</span>
              <span v-if="option.subtitle" class="block truncate text-[11px] text-muted-foreground">
                {{ option.subtitle }}
              </span>
            </span>
            <span
              v-if="!BUILTINS.includes(option.kind)"
              class="shrink-0 text-[10px] text-muted-foreground"
            >
              {{ kindLabel(option.kind) }}
            </span>
          </button>
          <p v-if="options.length === 0" class="px-2 py-3 text-xs text-muted-foreground">
            {{ filesLoading ? t("search.loading") : t("shortcuts.quick.noTarget") }}
          </p>
        </div>
      </ScrollArea>
    </div>
  </div>
</template>
