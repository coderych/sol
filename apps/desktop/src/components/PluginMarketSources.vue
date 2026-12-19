<script setup lang="ts">
import { computed, nextTick, onMounted, ref, toRaw, watch } from "vue";
import {
  PhCaretDown as ChevronDown,
  PhGitBranch as GitBranch,
  PhGlobe as Globe,
  PhFolderOpen as FolderOpen,
  PhPlus as Plus,
  PhArrowClockwise as RefreshCw,
  PhTrash as Trash2,
} from "@phosphor-icons/vue";
import {
  Button,
  Input,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from "@sol/ui";
import type { PluginMarketSource, PluginMarketSnapshot } from "@sol/core";
import SettingsGroup from "@/components/settings/SettingsGroup.vue";
import { useSettings } from "@/composables/use-settings";
import { useI18n } from "@/composables/use-i18n";
import { asHostError } from "@/lib/host";

const props = defineProps<{ statuses?: PluginMarketSnapshot["sources"]; loading?: boolean }>();
const emit = defineEmits<{ changed: []; refresh: [] }>();
const store = useSettings();
const { t } = useI18n();
const stored = computed(() => store.snapshot.value?.value.pluginSources ?? []);
const baseline = ref<PluginMarketSource[]>([]);
const draft = ref<PluginMarketSource[]>([]);
const busy = ref(false);
const conflict = ref(false);
const error = ref("");
const expanded = ref<string | null>(null);
function status(source: PluginMarketSource): string {
  if (!source.enabled) return t("plugins.market.disabled");
  const state = props.statuses?.find((status) => status.sourceId === source.id);
  return t(
    state?.error
      ? "plugins.sources.failed"
      : state?.refreshedAt
        ? "plugins.market.ready"
        : "plugins.market.pending",
  );
}
function incompatible(source: PluginMarketSource): number {
  return props.statuses?.find((status) => status.sourceId === source.id)?.incompatible ?? 0;
}
const dirty = computed(() => JSON.stringify(draft.value) !== JSON.stringify(baseline.value));

function sync(): void {
  baseline.value = structuredClone(toRaw(stored.value));
  draft.value = structuredClone(toRaw(stored.value));
  conflict.value = false;
  error.value = "";
}
function markConflict(): void {
  conflict.value = true;
  error.value = t("settings.conflict");
}
watch(
  stored,
  () => {
    if (busy.value) return;
    if (!dirty.value) sync();
    else if (JSON.stringify(stored.value) !== JSON.stringify(baseline.value)) markConflict();
  },
  { immediate: true },
);
onMounted(async () => {
  await store.ensureLoaded();
  if (!store.snapshot.value)
    error.value = store.error.value?.message ?? t("plugins.settingsChanged");
});
function add(): void {
  const id = crypto.randomUUID();
  expanded.value = id;
  draft.value.push({
    id,
    name: t("plugins.market.newSource"),
    kind: "index",
    url: "",
    enabled: true,
  });
}
function kind(source: PluginMarketSource, value: unknown): void {
  source.kind = value as PluginMarketSource["kind"];
  if (source.kind !== "git") {
    delete source.reference;
    delete source.path;
  }
  void save();
}
async function save(): Promise<void> {
  await nextTick();
  if (busy.value || conflict.value || !dirty.value) return;
  // 新增来源在填写地址前保持草稿，避免把不完整条目提交给设置校验。
  if (draft.value.some((source) => !source.url.trim())) return;
  busy.value = true;
  error.value = "";
  const submitted = structuredClone(toRaw(draft.value));
  for (const source of submitted) {
    if (!source.reference) delete source.reference;
    if (!source.path) delete source.path;
  }
  try {
    await store.ensureLoaded();
    const current = store.snapshot.value;
    if (!current) throw store.error.value ?? new Error(t("plugins.settingsChanged"));
    if (JSON.stringify(stored.value) !== JSON.stringify(baseline.value)) {
      markConflict();
      return;
    }
    const value = structuredClone(toRaw(current.value));
    value.pluginSources = submitted;
    await store.save(value, current.revision);
    if (JSON.stringify(stored.value) !== JSON.stringify(submitted)) markConflict();
    else {
      sync();
      emit("changed");
    }
  } catch (cause) {
    const issue = asHostError(cause);
    if (issue.code === "settings_conflict") markConflict();
    else error.value = issue.message;
  } finally {
    busy.value = false;
  }
}
async function remove(id: string): Promise<void> {
  if (busy.value || conflict.value) return;
  if (!baseline.value.some((source) => source.id === id)) {
    draft.value = draft.value.filter((source) => source.id !== id);
    if (expanded.value === id) expanded.value = null;
    return;
  }
  busy.value = true;
  error.value = "";
  const unsavedDrafts = structuredClone(
    toRaw(draft.value).filter((source) => !baseline.value.some((saved) => saved.id === source.id)),
  );
  try {
    await store.ensureLoaded();
    const current = store.snapshot.value;
    if (!current) throw store.error.value ?? new Error(t("plugins.settingsChanged"));
    if (JSON.stringify(stored.value) !== JSON.stringify(baseline.value)) {
      markConflict();
      return;
    }
    const value = structuredClone(toRaw(current.value));
    value.pluginSources = value.pluginSources.filter((source) => source.id !== id);
    await store.save(value, current.revision);
    baseline.value = structuredClone(toRaw(stored.value));
    draft.value = [...structuredClone(toRaw(stored.value)), ...unsavedDrafts];
    if (expanded.value === id) expanded.value = null;
    conflict.value = false;
    error.value = "";
    emit("changed");
  } catch (cause) {
    const issue = asHostError(cause);
    if (issue.code === "settings_conflict") markConflict();
    else error.value = issue.message;
  } finally {
    busy.value = false;
  }
}
async function reload(): Promise<void> {
  busy.value = true;
  await store.load();
  if (store.error.value) error.value = store.error.value.message;
  else {
    sync();
    emit("changed");
  }
  busy.value = false;
}
</script>

<template>
  <SettingsGroup
    class="@container"
    :title="t('plugins.sources.title')"
    :description="`${draft.length} / 16`"
    :aria-label="t('plugins.sources.title')"
  >
    <template #actions>
      <div class="flex items-center gap-2">
        <Button
          variant="ghost"
          size="icon-sm"
          :disabled="loading"
          :aria-label="t('plugins.market.refresh')"
          @click="emit('refresh')"
          ><RefreshCw class="size-4" :class="{ 'motion-safe:animate-spin': loading }"
        /></Button>
        <Button
          variant="outline"
          size="sm"
          :disabled="busy || conflict || !store.snapshot.value || draft.length >= 16"
          @click="add"
          ><Plus class="size-3.5" />{{ t("plugins.market.addSource") }}</Button
        >
      </div>
    </template>
    <div
      v-if="error"
      role="alert"
      class="sol-settings-block flex flex-wrap items-center justify-between gap-2 text-sm text-destructive"
    >
      <p>{{ error }}</p>
      <Button
        variant="outline"
        size="sm"
        :disabled="busy"
        @click="conflict || !store.snapshot.value ? reload() : save()"
        >{{
          t(conflict || !store.snapshot.value ? "settings.reload" : "plugins.behavior.retry")
        }}</Button
      >
    </div>
    <p v-if="!draft.length" class="sol-settings-block text-sm text-muted-foreground">
      {{ t("plugins.sources.empty") }}
    </p>
    <div class="sol-settings-rows">
      <fieldset
        v-for="source in draft"
        :key="source.id"
        :disabled="busy || conflict || !store.snapshot.value"
        class="min-w-0"
      >
        <div class="sol-settings-block flex flex-wrap items-center justify-between gap-2">
          <button
            type="button"
            class="flex min-w-0 flex-1 basis-40 items-center gap-3 rounded-md text-left focus-visible:bg-focus-background"
            :aria-expanded="expanded === source.id"
            @click="expanded = expanded === source.id ? null : source.id"
          >
            <component
              :is="
                source.kind === 'git' ? GitBranch : source.kind === 'directory' ? FolderOpen : Globe
              "
              class="size-4 shrink-0 text-muted-foreground"
            />
            <span class="min-w-0">
              <span class="block truncate text-sm font-medium">{{
                source.name || t("plugins.market.newSource")
              }}</span>
              <span class="mt-0.5 flex gap-2 text-xs text-muted-foreground">
                <span class="shrink-0">{{ t("plugins.market." + source.kind) }}</span>
                <span class="truncate" :title="source.url">{{
                  source.url || t("plugins.sources.enterAddress")
                }}</span>
              </span>
            </span>
          </button>
          <div class="ml-auto flex shrink-0 items-center gap-2">
            <span class="text-xs text-muted-foreground">{{ status(source) }}</span>
            <Switch
              v-model="source.enabled"
              :aria-label="t('plugins.market.enabled')"
              @update:model-value="save"
            />
            <Button
              variant="ghost"
              size="icon-sm"
              :aria-label="t('plugins.market.remove')"
              :title="t('plugins.market.remove')"
              @click="remove(source.id)"
              ><Trash2 class="size-3.5 text-muted-foreground"
            /></Button>
            <Button
              variant="ghost"
              size="icon-sm"
              :aria-label="t('plugins.sources.edit', { name: source.name })"
              :aria-expanded="expanded === source.id"
              @click="expanded = expanded === source.id ? null : source.id"
            >
              <ChevronDown
                class="size-3.5 text-muted-foreground"
                :class="{ 'rotate-180': expanded === source.id }"
              />
            </Button>
          </div>
        </div>
        <p
          v-if="statuses?.find((status) => status.sourceId === source.id)?.error"
          role="alert"
          class="break-words px-[14px] pb-3 text-xs text-destructive"
        >
          {{ statuses?.find((status) => status.sourceId === source.id)?.error?.message }}
        </p>
        <p v-if="incompatible(source)" class="px-[14px] pb-3 text-xs text-muted-foreground">
          {{ t("plugins.market.incompatible", { count: incompatible(source) }) }}
        </p>
        <div
          v-show="expanded === source.id"
          class="sol-settings-block space-y-3 border-t border-border-subtle"
        >
          <div class="space-y-4">
            <label
              class="grid min-w-0 items-center gap-2 text-xs @min-[420px]:grid-cols-[6rem_minmax(0,1fr)]"
              ><span>{{ t("plugins.market.sourceName") }}</span
              ><Input
                v-model="source.name"
                :aria-label="t('plugins.market.sourceName')"
                @change="save"
            /></label>
            <label
              class="grid min-w-0 items-center gap-2 text-xs @min-[420px]:grid-cols-[6rem_minmax(0,1fr)]"
              ><span>{{ t("plugins.market.kind") }}</span>
              <Select
                :model-value="source.kind"
                @update:model-value="(value) => kind(source, value)"
              >
                <SelectTrigger :aria-label="t('plugins.market.kind')" class="w-full"
                  ><SelectValue
                /></SelectTrigger>
                <SelectContent
                  ><SelectItem
                    v-for="value in ['index', 'directory', 'git']"
                    :key="value"
                    :value="value"
                    >{{ t("plugins.market." + value) }}</SelectItem
                  ></SelectContent
                >
              </Select>
            </label>
          </div>
          <label
            class="grid min-w-0 items-center gap-2 text-xs @min-[420px]:grid-cols-[6rem_minmax(0,1fr)]"
            ><span>{{ t("plugins.market.address") }}</span
            ><Input
              v-model="source.url"
              :aria-label="t('plugins.market.address')"
              :placeholder="
                source.kind === 'directory'
                  ? t('plugins.market.directoryAddress')
                  : 'https://example.com/index.json'
              "
              @change="save"
          /></label>
          <label
            v-if="source.kind === 'git'"
            class="grid min-w-0 items-center gap-2 text-xs @min-[420px]:grid-cols-[6rem_minmax(0,1fr)]"
            ><span>{{ t("plugins.market.reference") }}</span
            ><Input
              v-model="source.reference"
              :aria-label="t('plugins.market.reference')"
              placeholder="HEAD"
              @change="save"
          /></label>
          <label
            v-if="source.kind === 'git'"
            class="grid min-w-0 items-center gap-2 text-xs @min-[420px]:grid-cols-[6rem_minmax(0,1fr)]"
            ><span>{{ t("plugins.market.path") }}</span
            ><Input
              v-model="source.path"
              :aria-label="t('plugins.market.path')"
              placeholder="plugins/market"
              @change="save"
          /></label>
        </div>
      </fieldset>
    </div>
  </SettingsGroup>
</template>
