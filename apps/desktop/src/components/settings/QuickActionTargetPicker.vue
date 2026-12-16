<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useId, watch } from "vue";
import { PhWarningCircle as CircleAlert } from "@phosphor-icons/vue";
import {
  searchColumnar,
  normalizeQuery,
  compactQuery,
  isPluginCommandId,
  type PluginCommand,
  type AppEntry,
  type FileSearchHit,
  type QuickAction,
  type QuickActionKind,
  type UsageRecord,
} from "@sol/core";
import { Input, ScrollArea, Tooltip, TooltipContent, TooltipTrigger } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { host, listenHost, asHostError } from "@/lib/host";
import { hostCommandDescriptors } from "@/lib/host-commands";
import EntityIcon from "@/components/EntityIcon.vue";

interface ActionOption {
  kind: QuickActionKind;
  target: string | null;
  title: string;
  subtitle: string | null;
  iconUrl?: string | null;
}

const BUILTINS: readonly QuickActionKind[] = ["show", "settings", "toggle-display", "search"];

const props = defineProps<{ action: QuickAction }>();
const emit = defineEmits<{ select: [option: ActionOption] }>();
const { t, language } = useI18n();

const input = ref<InstanceType<typeof Input> | null>(null);
const open = ref(false);
const query = ref("");
const resultsQuery = ref("");
const searchPending = ref(false);
const apps = shallowRef<AppEntry[]>([]);
const files = shallowRef<FileSearchHit[]>([]);
const plugins = shallowRef<PluginCommand[]>([]);
const pluginsLoaded = ref(false);
const unavailable = computed(
  () =>
    pluginsLoaded.value &&
    props.action.kind === "command" &&
    isPluginCommandId(props.action.commandId ?? "") &&
    !plugins.value.some((command) => command.id === props.action.commandId),
);
const usage = ref<UsageRecord[]>([]);
const platform = ref<string | null>(null);
const filesLoading = ref(false);
const loadError = ref<string | null>(null);
const unlisteners: (() => void)[] = [];
const selectedIndex = ref(0);
const optionsId = useId();
let disposed = false;
let searchController: AbortController | null = null;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let requestSequence = 0;
let fileRevision = -1;
let fileSequence = 0;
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
  const text = resultsQuery.value.trim();
  const commandDescriptors = [
    ...hostCommandDescriptors(t, language.value, platform.value),
    ...plugins.value,
  ].map((command) => ({
    ...command,
    matches: [
      { type: "keyword" as const, value: command.name, mode: "fuzzy" as const },
      ...(command.matches?.filter((match) => match.type === "keyword") ?? []),
    ],
  }));
  const builtins: ActionOption[] = text
    ? []
    : BUILTINS.map((kind) => ({
        kind,
        target: null,
        title: t(`shortcuts.quick.${kind}`),
        subtitle: null,
      }));
  const outcome = searchColumnar({
    query: resultsQuery.value,
    apps: apps.value,
    files: text ? files.value : [],
    commands: commandDescriptors,
    usage: usage.value,
    capsule: null,
    limit: 20,
    now: Date.now(),
    requestId: requestSequence,
    signal: searchController?.signal,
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
        iconUrl: result.iconUrl,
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
  const pluginOptions: ActionOption[] = text
    ? []
    : plugins.value.slice(0, 10).map((command) => ({
        kind: "command",
        target: command.id,
        title: command.name,
        subtitle: null,
        iconUrl: command.iconUrl,
      }));
  return [...builtins, ...results, ...pluginOptions]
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
const popupStyle = ref<Record<string, string>>({});
const popupHeight = ref(60);

function updatePopupPosition(): void {
  const element = input.value?.$el as HTMLElement | undefined;
  if (!element) return;
  const rect = element.getBoundingClientRect();
  if (rect.bottom < 0 || rect.top > window.innerHeight) {
    close();
    return;
  }
  const desired = optionsHeight.value;
  const spaceBelow = window.innerHeight - rect.bottom - 8;
  const spaceAbove = rect.top - 8;
  const openUp = spaceBelow < Math.min(desired, 180) && spaceAbove > spaceBelow;
  popupHeight.value = Math.max(60, Math.min(desired, openUp ? spaceAbove : spaceBelow));
  popupStyle.value = {
    position: "fixed",
    left: `${rect.left}px`,
    width: `${rect.width}px`,
    height: `${popupHeight.value}px`,
    zIndex: "100",
    ...(openUp
      ? { bottom: `${window.innerHeight - rect.top + 4}px` }
      : { top: `${rect.bottom + 4}px` }),
  };
}

function addPopupListeners(): void {
  window.addEventListener("scroll", updatePopupPosition, true);
  window.addEventListener("resize", updatePopupPosition);
}

function removePopupListeners(): void {
  window.removeEventListener("scroll", updatePopupPosition, true);
  window.removeEventListener("resize", updatePopupPosition);
}

watch(open, (value) => {
  if (value) {
    addPopupListeners();
    void nextTick(updatePopupPosition);
  } else {
    removePopupListeners();
  }
});
watch(optionsHeight, () => {
  if (open.value) updatePopupPosition();
});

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

let pickerInitialized = false;
async function ensurePickerReady(): Promise<void> {
  if (pickerInitialized || disposed) return;
  pickerInitialized = true;
  for (const [event, load] of [
    ["files:indexed", loadFiles],
    ["apps:indexed", () => refreshCandidates()],
    ["plugins:changed", loadPlugins],
  ] as const) {
    const unlisten = await listenHost(event, () => void load());
    if (disposed) {
      unlisten();
      return;
    }
    unlisteners.push(unlisten);
  }
  await Promise.all([
    loadFiles(),
    pluginsLoaded.value ? Promise.resolve() : loadPlugins(),
    host
      .appInfo?.()
      .then((info) => {
        if (!disposed) platform.value = info.platform;
      })
      .catch(() => undefined),
    host
      .usageList(80)
      .then((records) => {
        if (!disposed) usage.value = records;
      })
      .catch(() => {
        usage.value = [];
      }),
  ]);
  if (!disposed) refreshCandidates();
}

function openDropdown(): void {
  clearTimeout(closeTimer);
  updatePopupPosition();
  open.value = true;
  void ensurePickerReady();
}

function scheduleClose(): void {
  clearTimeout(closeTimer);
  closeTimer = setTimeout(close, 120);
}

function choose(option: ActionOption): void {
  if (searchPending.value && query.value !== resultsQuery.value) return;
  emit("select", option);
  close();
  focusInput();
}

async function loadFiles(): Promise<void> {
  const sequence = ++fileSequence;
  try {
    const snapshot = await host.filesState();
    if (sequence !== fileSequence || snapshot.revision < fileRevision) return;
    fileRevision = snapshot.revision;
    void refreshCandidates();
    filesLoading.value = snapshot.indexing;
    loadError.value = snapshot.error;
  } catch (cause) {
    if (sequence === fileSequence) {
      files.value = [];
      filesLoading.value = false;
      loadError.value = asHostError(cause).message;
    }
  }
}

async function loadPlugins(): Promise<void> {
  try {
    const commands = await host.pluginsCommands();
    if (!disposed) {
      plugins.value = commands;
      pluginsLoaded.value = true;
    }
  } catch (cause) {
    if (!disposed) loadError.value = asHostError(cause).message;
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.isComposing || event.keyCode === 229) return;
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    close();
  } else if (open.value && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
    event.preventDefault();
    event.stopPropagation();
    const length = options.value.length;
    if (length)
      selectedIndex.value =
        (selectedIndex.value + (event.key === "ArrowDown" ? 1 : -1) + length) % length;
    void nextTick(() =>
      document
        .getElementById(`${optionsId}-${selectedIndex.value}`)
        ?.scrollIntoView({ block: "nearest" }),
    );
  } else if (open.value && event.key === "Enter") {
    event.preventDefault();
    event.stopPropagation();
    const option = options.value[selectedIndex.value];
    if (option) choose(option);
  }
}

function refreshCandidates(): void {
  clearTimeout(searchTimer);
  const sequence = ++requestSequence;
  searchController?.abort();
  searchController = new AbortController();
  const raw = query.value;
  const text = normalizeQuery(raw);
  searchPending.value = true;
  if (!text) {
    resultsQuery.value = "";
    apps.value = [];
    files.value = [];
  }
  const run = async () => {
    try {
      const candidates = await host.searchCandidates(
        text,
        compactQuery(text),
        usage.value
          .filter((record) => record.kind === "app")
          .map((record) => record.target.toLowerCase()),
      );
      if (disposed || sequence !== requestSequence) return;
      apps.value = candidates.apps;
      files.value = candidates.files;
      resultsQuery.value = raw;
      searchPending.value = false;
    } catch (cause) {
      if (disposed || sequence !== requestSequence) return;
      apps.value = [];
      files.value = [];
      loadError.value = asHostError(cause).message;
      resultsQuery.value = raw;
      searchPending.value = false;
    }
  };
  if (text) searchTimer = setTimeout(() => void run(), 150);
  else void run();
}

watch([query, usage], () => {
  if (open.value) refreshCandidates();
});
watch(
  () => options.value.map((option) => `${option.kind}:${option.target ?? ""}`).join("\0"),
  () => {
    selectedIndex.value = 0;
  },
);
onMounted(() => {
  void loadPlugins();
});

onBeforeUnmount(() => {
  clearTimeout(searchTimer);
  searchController?.abort();
  fileSequence++;
  disposed = true;
  for (const unlisten of unlisteners) unlisten();
  clearTimeout(closeTimer);
  removePopupListeners();
});
</script>

<template>
  <div class="w-full min-w-0">
    <div class="relative w-full min-w-0">
      <Input
        ref="input"
        v-model="query"
        :class="unavailable ? 'pr-24' : 'pr-10'"
        :placeholder="selectedLabel"
        :aria-label="t('shortcuts.quick.targetSearch')"
        role="combobox"
        :aria-expanded="open"
        :aria-controls="optionsId"
        :aria-activedescendant="
          open && options.length ? `${optionsId}-${selectedIndex}` : undefined
        "
        @focus="openDropdown"
        @blur="scheduleClose"
        @keydown="onKeydown"
      />
      <span class="pointer-events-none absolute inset-y-0 right-2 flex items-center gap-1">
        <span v-if="!BUILTINS.includes(props.action.kind)" class="text-xs text-muted-foreground">
          {{ kindLabel(props.action.kind) }}
        </span>
        <Tooltip v-if="unavailable">
          <TooltipTrigger
            type="button"
            class="pointer-events-auto shrink-0 rounded-sm text-destructive focus-visible:outline focus-visible:outline-1 focus-visible:outline-[var(--focus-border)]"
            :aria-label="t('plugins.shortcutUnavailable')"
          >
            <CircleAlert class="size-3.5" aria-hidden="true" />
          </TooltipTrigger>
          <TooltipContent>
            <span class="min-w-0">
              {{ t("plugins.shortcutUnavailable") }}
              <span class="block break-all opacity-70">{{ action.commandId }}</span>
            </span>
          </TooltipContent>
        </Tooltip>
      </span>
    </div>

    <div
      v-if="open"
      :style="popupStyle"
      class="overflow-hidden rounded-[var(--card-radius)] border border-border bg-card"
      @mousedown.prevent
    >
      <ScrollArea type="auto" class="h-full">
        <div
          :id="optionsId"
          class="p-1"
          role="listbox"
          :aria-busy="searchPending"
          data-slot="quick-action-options"
        >
          <button
            v-for="(option, index) in options"
            :key="`${option.kind}:${option.target ?? ''}`"
            type="button"
            role="option"
            :disabled="searchPending && query !== resultsQuery"
            :id="`${optionsId}-${index}`"
            :aria-selected="index === selectedIndex"
            :class="
              index === selectedIndex
                ? 'bg-[var(--result-selected-background)] text-foreground'
                : ''
            "
            class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm hover:bg-hover-background focus-visible:bg-muted"
            @click="choose(option)"
          >
            <EntityIcon
              :kind="
                option.kind === 'app'
                  ? 'app'
                  : option.kind === 'file' || option.kind === 'directory'
                    ? 'file'
                    : 'command'
              "
              :app-id="option.kind === 'app' ? (option.target ?? undefined) : undefined"
              :command-id="
                option.kind === 'command' ? (option.target ?? undefined) : `sol:${option.kind}`
              "
              :path="
                option.kind === 'file' || option.kind === 'directory'
                  ? (option.target ?? undefined)
                  : undefined
              "
              :src="option.iconUrl ?? undefined"
              :size="24"
              :alt="option.title"
            />
            <span class="min-w-0 flex-1">
              <span class="block truncate">{{ option.title }}</span>
              <span v-if="option.subtitle" class="block truncate text-xs text-muted-foreground">
                {{ option.subtitle }}
              </span>
            </span>
            <span
              v-if="!BUILTINS.includes(option.kind)"
              class="shrink-0 text-xs text-muted-foreground"
            >
              {{ kindLabel(option.kind) }}
            </span>
          </button>
          <p v-if="options.length === 0" class="px-2 py-3 text-xs text-muted-foreground">
            {{ loadError || (filesLoading ? t("search.loading") : t("shortcuts.quick.noTarget")) }}
          </p>
        </div>
      </ScrollArea>
    </div>
  </div>
</template>
