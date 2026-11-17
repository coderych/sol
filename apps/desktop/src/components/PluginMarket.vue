<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  PhCaretRight as ChevronRight,
  PhDownloadSimple as Download,
  PhPackage as Package,
  PhArrowClockwise as RefreshCw,
  PhMagnifyingGlass as Search,
  PhSlidersHorizontal as SlidersHorizontal,
} from "@phosphor-icons/vue";
import {
  Button,
  Input,
  ScrollArea,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from "@sol/ui";
import type {
  PluginInstallDraft,
  PluginMarketEntry,
  PluginMarketSnapshot,
  PluginSummary,
} from "@sol/core";
import PluginMarketSources from "@/components/PluginMarketSources.vue";
import { host, asHostError } from "@/lib/host";
import { useSettings } from "@/composables/use-settings";
import { useI18n } from "@/composables/use-i18n";

const props = defineProps<{
  installed: PluginSummary[];
  installing: boolean;
  initialPluginId?: string | null;
}>();
const emit = defineEmits<{ prepared: [draft: PluginInstallDraft] }>();
defineSlots<{
  actions(): unknown;
  notices(): unknown;
  installed(props: { plugin: PluginSummary }): unknown;
}>();
const store = useSettings();
const { t } = useI18n();
const market = ref<PluginMarketSnapshot>({ sources: [], plugins: [] });
const selections = ref<Record<string, string>>({});
const busy = ref(false);
const error = ref("");
const query = ref("");
const selectedId = ref<string | null>(props.initialPluginId ?? null);
const showSources = ref(false);
function inspect(id: string): void {
  selectedId.value = id;
  showSources.value = false;
}
let mounted = false;
let disposed = false;
let pending = false;
const sources = computed(() => store.snapshot.value?.value.pluginSources ?? []);
function matches(plugin: { name: string; id: string; description: string | null }): boolean {
  return `${plugin.name} ${plugin.id} ${plugin.description ?? ""}`
    .toLowerCase()
    .includes(query.value.toLowerCase());
}
const filteredInstalled = computed(() => props.installed.filter(matches));
const filteredMarket = computed(() =>
  market.value.plugins.filter((plugin) => matches(plugin) && !installed(plugin.id)),
);
const selectedPlugin = computed(() => {
  const candidates = [...filteredInstalled.value, ...filteredMarket.value];
  return candidates.find((plugin) => plugin.id === selectedId.value) ?? candidates[0];
});
const detail = computed(() =>
  market.value.plugins.find((plugin) => plugin.id === selectedPlugin.value?.id),
);
const installedDetail = computed(() =>
  filteredInstalled.value.find((plugin) => plugin.id === selectedPlugin.value?.id),
);
watch(query, () => (showSources.value = false));
const installed = (id: string) => props.installed.find((plugin) => plugin.id === id);
function sourceName(id: string): string {
  return sources.value.find((source) => source.id === id)?.name ?? id;
}
function allowed(plugin: PluginMarketEntry, sourceId: string): boolean {
  const previous = installed(plugin.id);
  return (
    !previous || (!previous.official && !previous.uninstallPending && previous.source === sourceId)
  );
}
function selected(plugin: PluginMarketEntry): string {
  const choice = selections.value[plugin.id];
  return (
    plugin.offers.find((offer) => offer.offerId === choice && allowed(plugin, offer.sourceId))
      ?.offerId ??
    plugin.offers.find((offer) => allowed(plugin, offer.sourceId))?.offerId ??
    ""
  );
}
async function load(refresh: boolean): Promise<void> {
  if (disposed) return;
  if (busy.value) {
    pending = true;
    return;
  }
  busy.value = true;
  error.value = "";
  try {
    market.value = await host.pluginsMarket(refresh);
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = false;
    if (pending) {
      pending = false;
      void load(false);
    }
  }
}
async function prepare(plugin: PluginMarketEntry): Promise<void> {
  selectedId.value = plugin.id;
  busy.value = true;
  error.value = "";
  try {
    const next = await host.pluginsMarketPrepare(selected(plugin));
    if (disposed) await host.pluginsDiscard(next.token);
    else emit("prepared", next);
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = false;
    if (pending) {
      pending = false;
      void load(false);
    }
  }
}
watch(sources, () => {
  market.value = { sources: [], plugins: [] };
  if (mounted) void load(false);
});
onMounted(async () => {
  await store.ensureLoaded();
  mounted = true;
  await load(true);
});
onBeforeUnmount(() => {
  disposed = true;
  mounted = false;
});
</script>

<template>
  <div class="@container flex h-full min-h-0 flex-col">
    <p v-if="error" role="alert" class="border-b border-border px-4 py-3 text-sm text-destructive">
      {{ error }}
    </p>
    <div class="flex min-h-0 flex-1 flex-col @min-[560px]:flex-row">
      <aside
        :aria-label="t('plugins.list')"
        class="flex max-h-[40%] min-h-0 shrink-0 flex-col border-b border-border @min-[560px]:max-h-none @min-[560px]:w-52 @min-[560px]:border-r @min-[560px]:border-b-0"
      >
        <div class="flex items-center gap-1 border-b border-border px-3 py-3">
          <div class="relative min-w-0 flex-1">
            <Search
              class="pointer-events-none absolute top-2.5 left-2.5 size-3.5 text-muted-foreground"
            />
            <Input
              v-model="query"
              class="h-9 rounded-md pl-8 text-xs"
              :placeholder="t('plugins.searchAll')"
              :aria-label="t('plugins.searchAll')"
            />
          </div>
          <slot name="actions" />
        </div>
        <ScrollArea class="min-h-0 flex-1">
          <div class="space-y-4 px-2 py-3">
            <section :aria-label="t('plugins.market.installed')">
              <div
                class="mb-1 flex items-center justify-between px-3 py-1 text-[11px] font-medium text-muted-foreground"
              >
                <h3>{{ t("plugins.market.installed") }}</h3>
                <span>{{ filteredInstalled.length }}</span>
              </div>
              <button
                v-for="plugin in filteredInstalled"
                :key="plugin.id"
                type="button"
                class="relative flex w-full items-center gap-2.5 rounded-md border border-transparent px-2.5 py-1.5 text-left before:absolute before:inset-y-2 before:left-0 before:w-0.5 before:rounded-full focus-visible:border-focus-border"
                :class="
                  !showSources && selectedPlugin?.id === plugin.id
                    ? 'bg-accent text-foreground before:bg-foreground'
                    : 'hover:bg-hover-background'
                "
                :aria-current="
                  !showSources && selectedPlugin?.id === plugin.id ? 'true' : undefined
                "
                :aria-label="plugin.name"
                @click="inspect(plugin.id)"
              >
                <img :src="plugin.iconUrl" alt="" class="size-7 shrink-0 rounded-md" />
                <span class="min-w-0 flex-1">
                  <span class="block truncate text-[13px] leading-5 font-medium">{{
                    plugin.name
                  }}</span>
                  <span class="mt-0.5 block truncate text-[10px] leading-3.5 text-muted-foreground"
                    >{{ plugin.version }} ·
                    {{
                      plugin.source ? sourceName(plugin.source) : t("plugins.market.local")
                    }}</span
                  >
                </span>
                <span
                  v-if="!plugin.enabled"
                  class="size-1.5 shrink-0 rounded-full bg-muted-foreground"
                  :title="t('plugins.disable')"
                />
              </button>
              <p v-if="!filteredInstalled.length" class="px-3 py-2 text-xs text-muted-foreground">
                {{ t("plugins.noneInstalled") }}
              </p>
            </section>
            <section :aria-label="t('plugins.available')" class="border-t border-border pt-3">
              <div
                class="mb-1 flex items-center justify-between px-3 py-1 text-[11px] font-medium text-muted-foreground"
              >
                <h3>{{ t("plugins.available") }}</h3>
                <div class="flex items-center gap-2">
                  <span>{{ filteredMarket.length }}</span>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    class="size-5"
                    :disabled="busy"
                    :aria-label="t(busy ? 'plugins.market.loading' : 'plugins.market.refresh')"
                    :title="t('plugins.market.refresh')"
                    @click="load(true)"
                  >
                    <RefreshCw class="size-3" :class="{ 'animate-spin': busy }" />
                  </Button>
                </div>
              </div>
              <button
                v-for="plugin in filteredMarket"
                :key="plugin.id"
                type="button"
                class="relative flex w-full items-center gap-2.5 rounded-md border border-transparent px-2.5 py-1.5 text-left before:absolute before:inset-y-2 before:left-0 before:w-0.5 before:rounded-full focus-visible:border-focus-border"
                :class="
                  !showSources && selectedPlugin?.id === plugin.id
                    ? 'bg-accent text-foreground before:bg-foreground'
                    : 'hover:bg-hover-background'
                "
                :aria-current="
                  !showSources && selectedPlugin?.id === plugin.id ? 'true' : undefined
                "
                :aria-label="plugin.name"
                @click="inspect(plugin.id)"
              >
                <span
                  class="flex size-7 shrink-0 items-center justify-center rounded-md bg-accent text-xs font-semibold"
                  >{{ plugin.name.slice(0, 1) }}</span
                >
                <span class="min-w-0 flex-1">
                  <span class="block truncate text-[13px] leading-5 font-medium">{{
                    plugin.name
                  }}</span>
                  <span class="mt-0.5 block truncate text-[10px] leading-3.5 text-muted-foreground"
                    >{{ plugin.version }} · {{ sourceName(plugin.offers[0]?.sourceId ?? "") }}</span
                  >
                </span>
              </button>
              <p
                v-if="!filteredMarket.length"
                role="status"
                class="px-3 py-2 text-xs leading-relaxed text-muted-foreground"
              >
                {{
                  t(
                    busy
                      ? "plugins.market.loading"
                      : sources.length
                        ? "plugins.noneAvailable"
                        : "plugins.market.noSources",
                  )
                }}
              </p>
            </section>
          </div>
        </ScrollArea>
        <button
          type="button"
          class="flex shrink-0 items-center gap-3 border-t border-border px-4 py-3 text-left focus-visible:bg-focus-background"
          :class="showSources ? 'bg-accent' : 'hover:bg-hover-background'"
          :aria-label="t('plugins.sources.manage')"
          :aria-current="showSources ? 'true' : undefined"
          @click="showSources = true"
        >
          <SlidersHorizontal class="size-4 shrink-0 text-muted-foreground" />
          <span class="min-w-0 flex-1">
            <span class="block text-xs font-medium">{{ t("plugins.sources.title") }}</span>
            <span class="mt-1 block text-[11px] text-muted-foreground">{{
              t("plugins.sources.summary", {
                enabled: sources.filter((source) => source.enabled).length,
                count: sources.length,
              })
            }}</span>
          </span>
          <span
            v-if="market.sources.some((source) => source.error)"
            class="size-1.5 rounded-full bg-destructive"
          />
          <ChevronRight class="size-3.5 text-muted-foreground" />
        </button>
      </aside>
      <ScrollArea class="min-h-0 min-w-0 flex-1 bg-card">
        <div class="mx-auto max-w-5xl space-y-5 px-5 py-5 @min-[760px]:px-6">
          <slot name="notices" />
          <PluginMarketSources
            v-show="showSources"
            :statuses="market.sources"
            :loading="busy"
            @changed="load(false)"
            @refresh="load(true)"
          />
          <template v-if="!showSources">
            <template v-if="installedDetail">
              <slot name="installed" :plugin="installedDetail" />
              <section
                v-if="detail"
                class="space-y-3 border-t border-border pt-4"
                :aria-label="t('plugins.market.checkUpdate')"
              >
                <h3 class="text-sm font-medium">{{ t("plugins.market.checkUpdate") }}</h3>
                <div class="flex flex-wrap items-center gap-2">
                  <Select
                    :model-value="selected(detail)"
                    :disabled="busy || installing"
                    @update:model-value="(value) => (selections[detail!.id] = String(value))"
                  >
                    <SelectTrigger
                      :aria-label="t('plugins.market.version')"
                      class="min-w-0 flex-1 basis-36 text-xs"
                      ><SelectValue :placeholder="t('plugins.market.boundUnavailable')"
                    /></SelectTrigger>
                    <SelectContent
                      ><SelectItem
                        v-for="offer in detail.offers"
                        :key="offer.offerId"
                        :value="offer.offerId"
                        :disabled="!allowed(detail, offer.sourceId)"
                        >{{ offer.version }} · {{ sourceName(offer.sourceId) }}</SelectItem
                      ></SelectContent
                    >
                  </Select>
                  <Button
                    size="sm"
                    :disabled="busy || installing || !selected(detail)"
                    @click="prepare(detail)"
                    ><Download class="size-3.5" />{{ t("plugins.market.checkUpdate") }}</Button
                  >
                </div>
                <p class="text-xs text-muted-foreground">{{ t("plugins.market.boundHint") }}</p>
              </section>
            </template>
            <article v-else-if="detail" class="space-y-6">
              <div class="space-y-4">
                <div class="flex items-center gap-3">
                  <span
                    class="flex size-10 shrink-0 items-center justify-center rounded-lg bg-background"
                    ><Package class="size-5"
                  /></span>
                  <div class="min-w-0 flex-1">
                    <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
                      <h2 class="text-xl font-semibold tracking-tight">{{ detail.name }}</h2>
                      <span class="text-xs text-muted-foreground">{{ detail.version }}</span>
                    </div>
                    <p class="mt-1 text-xs text-muted-foreground">
                      {{ sourceName(detail.offers[0]?.sourceId ?? "") }}
                    </p>
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <Button
                    variant="outline"
                    size="xs"
                    :disabled="busy || installing || !selected(detail)"
                    @click="prepare(detail)"
                    ><Download class="size-3" />{{ t("plugins.market.checkInstall") }}</Button
                  >
                </div>
              </div>
              <Tabs :key="detail.id" default-value="description" class="gap-5">
                <TabsList :aria-label="t('plugins.market.details')">
                  <TabsTrigger value="description">{{
                    t("plugins.market.description")
                  }}</TabsTrigger>
                  <TabsTrigger value="versions">{{ t("plugins.market.version") }}</TabsTrigger>
                </TabsList>
                <TabsContent
                  value="description"
                  force-mount
                  class="space-y-6 data-[state=inactive]:hidden"
                >
                  <section class="space-y-3" :aria-label="t('plugins.market.description')">
                    <h3 class="text-sm font-semibold">{{ t("plugins.detail.introduction") }}</h3>
                    <p class="whitespace-pre-line text-sm leading-7 text-muted-foreground">
                      {{ detail.description || t("plugins.detail.noDescription") }}
                    </p>
                  </section>
                  <section class="space-y-3" :aria-label="t('plugins.detail.info')">
                    <h3 class="text-sm font-semibold">{{ t("plugins.detail.info") }}</h3>
                    <dl class="divide-y divide-border border-y border-border text-xs">
                      <div class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-3">
                        <dt class="text-muted-foreground">
                          {{ t("plugins.market.pluginVersion") }}
                        </dt>
                        <dd>{{ detail.version }}</dd>
                      </div>
                      <div class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-3">
                        <dt class="text-muted-foreground">{{ t("plugins.market.source") }}</dt>
                        <dd class="break-all text-right">
                          {{ sourceName(detail.offers[0]?.sourceId ?? "") }}
                        </dd>
                      </div>
                      <div class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-3">
                        <dt class="text-muted-foreground">{{ t("plugins.market.identifier") }}</dt>
                        <dd class="break-all text-right text-muted-foreground">{{ detail.id }}</dd>
                      </div>
                    </dl>
                  </section>

                  <p class="text-xs leading-relaxed text-muted-foreground">
                    {{ t("plugins.market.trust") }}
                  </p>
                </TabsContent>
                <TabsContent
                  value="versions"
                  force-mount
                  class="space-y-3 data-[state=inactive]:hidden"
                >
                  <h3 class="text-sm font-medium">{{ t("plugins.market.version") }}</h3>
                  <Select
                    :model-value="selected(detail)"
                    :disabled="busy || installing"
                    @update:model-value="(value) => (selections[detail!.id] = String(value))"
                  >
                    <SelectTrigger
                      :aria-label="t('plugins.market.version')"
                      class="w-52 max-w-full min-w-0 text-xs"
                      ><SelectValue :placeholder="t('plugins.market.boundUnavailable')"
                    /></SelectTrigger>
                    <SelectContent
                      ><SelectItem
                        v-for="offer in detail.offers"
                        :key="offer.offerId"
                        :value="offer.offerId"
                        :disabled="!allowed(detail, offer.sourceId)"
                        >{{ offer.version }} · {{ sourceName(offer.sourceId) }}</SelectItem
                      ></SelectContent
                    >
                  </Select>
                </TabsContent>
              </Tabs>
            </article>
            <div
              v-else
              class="flex min-h-64 flex-col items-center justify-center gap-3 text-center text-muted-foreground"
            >
              <Package class="size-9 opacity-50" />
              <p class="text-sm">{{ t(query ? "plugins.market.empty" : "plugins.empty") }}</p>
            </div>
          </template>
        </div>
      </ScrollArea>
    </div>
  </div>
</template>
