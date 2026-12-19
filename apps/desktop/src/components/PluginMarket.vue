<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  PhAppWindow as AppWindow,
  PhCaretDown as ChevronDown,
  PhCaretRight as ChevronRight,
  PhDownloadSimple as Download,
  PhPackage as Package,
  PhMagnifyingGlass as Search,
  PhSlidersHorizontal as SlidersHorizontal,
  PhTerminalWindow as Terminal,
} from "@phosphor-icons/vue";
import { Button, Input, ScrollArea, Tabs, TabsContent, TabsList, TabsTrigger } from "@sol/ui";
import type {
  PluginInstallDraft,
  PluginMarketEntry,
  PluginMarketOffer,
  PluginMarketSnapshot,
  PluginSummary,
} from "@sol/core";
import EntityIcon from "@/components/EntityIcon.vue";
import PluginHttpScopes from "@/components/PluginHttpScopes.vue";
import PluginMarketSources from "@/components/PluginMarketSources.vue";
import SettingsGroup from "@/components/settings/SettingsGroup.vue";
import { host, asHostError } from "@/lib/host";
import { uniqueCommandMatches } from "@/lib/command-tags";
import {
  isHighRiskPermission,
  sortInstalledPlugins,
  sortMarketPlugins,
} from "@/lib/plugins-manager";
import { compareVersions, isNewerVersion } from "@/lib/plugin-version";
import { useSettings } from "@/composables/use-settings";
import { useI18n } from "@/composables/use-i18n";

const props = defineProps<{
  installed: PluginSummary[];
  installing: boolean;
  initialPluginId?: string | null;
}>();
const emit = defineEmits<{
  prepared: [draft: PluginInstallDraft];
  stopRunning: [plugin: PluginSummary];
  chooseVersion: [
    choice: {
      offers: PluginMarketOffer[];
      selectedOfferId: string;
      select: (offer: PluginMarketOffer) => void;
    },
  ];
}>();
defineSlots<{
  actions(): unknown;
  notices(): unknown;
  installed(props: { plugin: PluginSummary; offers: PluginMarketOffer[] }): unknown;
}>();
const store = useSettings();
const { t } = useI18n();
const market = ref<PluginMarketSnapshot>({ sources: [], plugins: [] });
const selections = ref<Record<string, string>>({});
const busy = ref(false);
const query = ref("");
const selectedId = ref<string | null>(props.initialPluginId ?? null);
const showSources = ref(false);
type DetailTab = "description" | "changelog" | "commands" | "permissions";
const detailTab = ref<DetailTab>("description");
function setDetailTab(value: string | number): void {
  detailTab.value = String(value) as DetailTab;
}
function inspect(id: string): void {
  selectedId.value = id;
  showSources.value = false;
}
let mounted = false;
let disposed = false;
let pending = false;
const sources = computed(() => store.snapshot.value?.value.pluginSources ?? []);
const sourcesKey = computed(() => JSON.stringify(sources.value));
function matches(plugin: { name: string; id: string; description: string | null }): boolean {
  return `${plugin.name} ${plugin.id} ${plugin.description ?? ""}`
    .toLowerCase()
    .includes(query.value.toLowerCase());
}
const filteredInstalled = computed(() => sortInstalledPlugins(props.installed.filter(matches)));
const filteredMarket = computed(() =>
  sortMarketPlugins(
    market.value.plugins.filter((plugin) => matches(plugin) && !installed(plugin.id)),
  ),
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
  // 不兼容或加载失败的记录允许从任意来源重装兼容版本。
  return (
    !previous ||
    Boolean(previous.incompatible) ||
    Boolean(previous.broken) ||
    (!previous.uninstallPending && previous.source === sourceId)
  );
}
function offersFor(id: string): PluginMarketOffer[] {
  const plugin = market.value.plugins.find((entry) => entry.id === id);
  return plugin ? plugin.offers.filter((offer) => allowed(plugin, offer.sourceId)) : [];
}
function hasUpdate(plugin: PluginSummary): boolean {
  return offersFor(plugin.id).some((offer) => isNewerVersion(offer.version, plugin.version));
}
const changelogOffers = computed(() =>
  (detail.value ? offersFor(detail.value.id) : [])
    .filter((offer) => Boolean(offer.changelog?.trim()))
    .sort((left, right) => compareVersions(right.version, left.version)),
);
const versionOptions = computed(() => (detail.value ? offersFor(detail.value.id) : []));
const selectedOffer = computed(() => {
  const choice = detail.value && selections.value[detail.value.id];
  return versionOptions.value.find((offer) => offer.offerId === choice) ?? versionOptions.value[0];
});
const offerCommands = computed(() => selectedOffer.value?.commands ?? []);
const offerPermissions = computed(() => selectedOffer.value?.permissions ?? []);
const offerHttpScopes = computed(() => selectedOffer.value?.httpScopes ?? []);
function chooseVersion(): void {
  const id = detail.value?.id;
  if (!id || !selectedOffer.value) return;
  emit("chooseVersion", {
    offers: versionOptions.value,
    selectedOfferId: selectedOffer.value.offerId,
    select: (offer) => (selections.value[id] = offer.offerId),
  });
}
const incompatible = computed(() =>
  market.value.sources.reduce((total, source) => total + source.incompatible, 0),
);
async function load(refresh: boolean): Promise<void> {
  if (disposed) return;
  if (busy.value) {
    pending = true;
    return;
  }
  busy.value = true;
  try {
    market.value = await host.pluginsMarket(refresh);
  } catch (cause) {
    void host.notifyError(asHostError(cause).message).catch(() => {});
  } finally {
    busy.value = false;
    if (pending) {
      pending = false;
      void load(false);
    }
  }
}
async function prepare(): Promise<void> {
  if (!detail.value || !selectedOffer.value) return;
  selectedId.value = detail.value.id;
  busy.value = true;
  try {
    const next = await host.pluginsMarketPrepare(selectedOffer.value.offerId);
    if (disposed) await host.pluginsDiscard(next.token);
    else emit("prepared", next);
  } catch (cause) {
    void host.notifyError(asHostError(cause).message).catch(() => {});
  } finally {
    busy.value = false;
    if (pending) {
      pending = false;
      void load(false);
    }
  }
}
defineExpose({ refresh: () => load(true) });
watch(sourcesKey, () => {
  market.value = { sources: [], plugins: [] };
  if (mounted) void load(false);
});
onMounted(async () => {
  await store.ensureLoaded();
  if (disposed) return;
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
    <div class="flex min-h-0 flex-1 flex-col @min-[560px]:flex-row">
      <aside
        :aria-label="t('plugins.list')"
        class="flex max-h-[40%] min-h-0 shrink-0 flex-col border-b border-border-subtle bg-sidebar/45 @min-[560px]:max-h-none @min-[560px]:w-52 @min-[560px]:border-r @min-[560px]:border-b-0"
      >
        <div class="flex items-center gap-1.5 border-b border-border-subtle px-2.5 py-2">
          <div class="relative min-w-0 flex-1">
            <Search
              class="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
            />
            <Input
              v-model="query"
              class="h-7 rounded-lg pl-7.5 text-xs"
              :placeholder="t('plugins.searchAll')"
              :aria-label="t('plugins.searchAll')"
            />
          </div>
          <slot name="actions" />
        </div>
        <div
          class="min-h-0 flex-1 overflow-y-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        >
          <div class="space-y-4 px-2 py-2.5">
            <section :aria-label="t('plugins.market.installed')">
              <div
                class="mb-1 flex items-center justify-between px-2 py-0.5 text-[11px] font-semibold tracking-[0.04em] uppercase text-muted-foreground/80"
              >
                <h3>{{ t("plugins.market.installed") }}</h3>
                <span class="font-mono text-[10.5px] font-normal tabular-nums">{{
                  filteredInstalled.length
                }}</span>
              </div>
              <div class="space-y-0.5">
                <div
                  v-for="plugin in filteredInstalled"
                  :key="plugin.id"
                  class="relative flex w-full items-center gap-2 rounded-lg border px-2 py-1.5 transition-[background-color,border-color,box-shadow] duration-[110ms]"
                  :class="
                    !showSources && selectedPlugin?.id === plugin.id
                      ? 'border-border bg-card text-foreground shadow-[var(--shadow-xs)]'
                      : 'border-transparent hover:bg-hover-background'
                  "
                >
                  <button
                    type="button"
                    class="flex min-w-0 flex-1 items-center gap-2 text-left outline-none"
                    :aria-current="
                      !showSources && selectedPlugin?.id === plugin.id ? 'true' : undefined
                    "
                    :aria-label="plugin.name"
                    @click="inspect(plugin.id)"
                  >
                    <EntityIcon kind="asset" :src="plugin.iconUrl" :size="24" />
                    <span class="min-w-0 flex-1">
                      <span class="flex min-w-0 items-center gap-1.5">
                        <span class="min-w-0 truncate text-xs leading-4 font-medium">{{
                          plugin.name
                        }}</span>
                        <span
                          v-if="plugin.development"
                          class="shrink-0 rounded bg-amber-500/15 px-1 text-xs font-medium text-amber-600 dark:text-amber-400"
                          :title="t('plugins.dev')"
                          >DEV</span
                        >
                      </span>
                      <span class="mt-0.5 block truncate text-xs text-muted-foreground">{{
                        plugin.version
                      }}</span>
                    </span>
                    <span
                      v-if="hasUpdate(plugin)"
                      class="shrink-0 rounded-full bg-primary/10 px-1.5 py-0.5 text-xs leading-none font-medium text-primary"
                      :title="t('plugins.market.updateAvailable')"
                      :aria-label="t('plugins.market.updateAvailable')"
                      >{{ t("plugins.market.updateBadge") }}</span
                    >
                    <span
                      v-if="!plugin.enabled"
                      class="size-1.5 shrink-0 rounded-full bg-muted-foreground"
                      :title="t('plugins.disable')"
                    />
                  </button>
                  <button
                    v-if="plugin.running"
                    type="button"
                    class="flex size-5 shrink-0 items-center justify-center rounded-full outline-none"
                    :title="t('plugins.stop')"
                    :aria-label="t('plugins.running')"
                    @click="emit('stopRunning', plugin)"
                  >
                    <span class="size-1.5 rounded-full bg-emerald-500" aria-hidden="true" />
                  </button>
                </div>
              </div>
              <p v-if="!filteredInstalled.length" class="px-2 py-2 text-xs text-muted-foreground">
                {{ t("plugins.noneInstalled") }}
              </p>
            </section>
            <section
              :aria-label="t('plugins.available')"
              class="border-t border-border-subtle pt-3"
            >
              <div
                class="mb-1 flex items-center justify-between px-2 py-0.5 text-[11px] font-semibold tracking-[0.04em] uppercase text-muted-foreground/80"
              >
                <h3>{{ t("plugins.available") }}</h3>
                <span class="font-mono text-[10.5px] font-normal tabular-nums">{{
                  filteredMarket.length
                }}</span>
              </div>
              <p
                v-if="incompatible"
                role="status"
                class="px-2 py-1 text-xs leading-relaxed text-muted-foreground"
              >
                {{ t("plugins.market.incompatible", { count: incompatible }) }}
              </p>
              <div class="space-y-0.5">
                <button
                  v-for="plugin in filteredMarket"
                  :key="plugin.id"
                  type="button"
                  class="relative flex w-full items-center gap-2 rounded-lg border px-2 py-1.5 text-left transition-[background-color,border-color,box-shadow] duration-[110ms] focus-visible:border-focus-border"
                  :class="
                    !showSources && selectedPlugin?.id === plugin.id
                      ? 'border-border bg-card text-foreground shadow-[var(--shadow-xs)]'
                      : 'border-transparent hover:bg-hover-background'
                  "
                  :aria-current="
                    !showSources && selectedPlugin?.id === plugin.id ? 'true' : undefined
                  "
                  :aria-label="plugin.name"
                  @click="inspect(plugin.id)"
                >
                  <EntityIcon kind="asset" :src="plugin.icon" :size="24" />
                  <span class="min-w-0 flex-1">
                    <span class="block truncate text-xs leading-4 font-medium">{{
                      plugin.name
                    }}</span>
                    <span
                      class="mt-0.5 block truncate font-mono text-[11px] text-muted-foreground"
                      >{{ plugin.version }}</span
                    >
                  </span>
                </button>
              </div>
              <p
                v-if="!filteredMarket.length"
                role="status"
                class="px-2 py-2 text-xs leading-relaxed text-muted-foreground"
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
        </div>
        <button
          type="button"
          class="flex shrink-0 items-center gap-3 border-t border-border px-4 py-2 text-left focus-visible:bg-focus-background"
          :class="showSources ? 'bg-accent' : 'hover:bg-hover-background'"
          :aria-label="t('plugins.sources.manage')"
          :aria-current="showSources ? 'true' : undefined"
          @click="showSources = true"
        >
          <SlidersHorizontal class="size-4 shrink-0 text-muted-foreground" />
          <span class="min-w-0 flex-1">
            <span class="block text-xs font-medium">{{ t("plugins.sources.title") }}</span>
            <span class="mt-1 block text-xs text-muted-foreground">{{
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
      <div class="flex min-h-0 min-w-0 flex-1 flex-col bg-background">
        <ScrollArea v-show="showSources" class="min-h-0 flex-1">
          <div class="mx-auto max-w-5xl space-y-5 px-5 py-5 @min-[760px]:px-6">
            <slot name="notices" />
            <PluginMarketSources
              :statuses="market.sources"
              :loading="busy"
              @changed="load(false)"
              @refresh="load(true)"
            />
          </div>
        </ScrollArea>
        <template v-if="!showSources">
          <template v-if="installedDetail">
            <slot
              name="installed"
              :plugin="installedDetail"
              :offers="offersFor(installedDetail.id)"
            />
          </template>
          <article v-else-if="detail" class="flex h-full min-h-0 flex-col">
            <div
              class="mx-auto flex w-full max-w-5xl shrink-0 items-center gap-3 px-5 pt-5 @min-[760px]:px-6"
            >
              <EntityIcon kind="asset" :src="detail.icon" :size="36" />
              <div class="flex min-w-0 flex-1 items-center gap-2">
                <h2 class="truncate text-base font-semibold" :title="detail.name">
                  {{ detail.name }}
                </h2>
                <button
                  v-if="selectedOffer"
                  type="button"
                  class="inline-flex shrink-0 items-center gap-1 rounded-md border border-border px-2 py-0.5 text-xs text-muted-foreground hover:bg-hover-background hover:text-foreground disabled:opacity-50"
                  :aria-label="t('plugins.version.title')"
                  aria-haspopup="listbox"
                  :disabled="busy || installing"
                  @click="chooseVersion"
                >
                  {{ selectedOffer.version }}
                  <ChevronDown class="size-3" aria-hidden="true" />
                </button>
                <span v-else class="shrink-0 text-xs text-muted-foreground">{{
                  detail.version
                }}</span>
              </div>
              <Button size="xs" :disabled="busy || installing || !selectedOffer" @click="prepare"
                ><Download class="size-3" />{{ t("plugins.market.install") }}</Button
              >
            </div>
            <Tabs
              :key="detail.id"
              :model-value="detailTab"
              class="mt-5 min-h-0 flex-1 gap-0"
              @update:model-value="setDetailTab"
            >
              <div class="mx-auto w-full max-w-5xl shrink-0 px-5 @min-[760px]:px-6">
                <TabsList :aria-label="t('plugins.market.details')">
                  <TabsTrigger value="description">{{
                    t("plugins.market.description")
                  }}</TabsTrigger>
                  <TabsTrigger value="changelog">{{ t("plugins.market.changelog") }}</TabsTrigger>
                  <TabsTrigger value="commands">{{ t("plugins.detail.commands") }}</TabsTrigger>
                  <TabsTrigger value="permissions">{{
                    t("plugins.detail.permissions")
                  }}</TabsTrigger>
                </TabsList>
              </div>
              <TabsContent
                value="description"
                force-mount
                class="min-h-0 flex-1 data-[state=inactive]:hidden"
              >
                <ScrollArea class="h-full">
                  <div class="mx-auto max-w-5xl space-y-5 px-5 pt-5 pb-5 @min-[760px]:px-6">
                    <p class="whitespace-pre-line text-sm leading-relaxed text-muted-foreground">
                      {{ detail.description || t("plugins.detail.noDescription") }}
                    </p>
                    <SettingsGroup
                      :level="3"
                      :title="t('plugins.detail.info')"
                      :aria-label="t('plugins.detail.info')"
                    >
                      <div
                        v-if="selectedOffer"
                        class="sol-settings-row flex items-center justify-between gap-4"
                      >
                        <span class="shrink-0 text-sm text-muted-foreground">{{
                          t("plugins.market.source")
                        }}</span>
                        <span class="min-w-0 break-all text-right text-xs">{{
                          sourceName(selectedOffer.sourceId)
                        }}</span>
                      </div>
                      <div class="sol-settings-row flex items-center justify-between gap-4">
                        <span class="shrink-0 text-sm text-muted-foreground">{{
                          t("plugins.market.identifier")
                        }}</span>
                        <span class="min-w-0 break-all text-right text-xs text-muted-foreground">{{
                          detail.id
                        }}</span>
                      </div>
                    </SettingsGroup>
                  </div>
                </ScrollArea>
              </TabsContent>
              <TabsContent
                value="changelog"
                force-mount
                class="min-h-0 flex-1 data-[state=inactive]:hidden"
              >
                <ScrollArea class="h-full">
                  <div class="mx-auto max-w-5xl space-y-5 px-5 pt-5 pb-5 @min-[760px]:px-6">
                    <SettingsGroup
                      :level="3"
                      v-for="offer in changelogOffers"
                      :key="offer.offerId"
                      :title="offer.version"
                      :description="sourceName(offer.sourceId)"
                    >
                      <div class="sol-settings-block">
                        <p class="whitespace-pre-line text-sm leading-7 text-muted-foreground">
                          {{ offer.changelog }}
                        </p>
                      </div>
                    </SettingsGroup>
                    <p v-if="!changelogOffers.length" class="text-sm text-muted-foreground">
                      {{ t("plugins.market.noChangelog") }}
                    </p>
                  </div>
                </ScrollArea>
              </TabsContent>
              <TabsContent
                value="commands"
                force-mount
                class="min-h-0 flex-1 data-[state=inactive]:hidden"
              >
                <ScrollArea class="h-full">
                  <div class="mx-auto max-w-5xl px-5 pt-5 pb-5 @min-[760px]:px-6">
                    <div v-if="offerCommands.length" class="sol-settings-group-card">
                      <div class="sol-settings-group-body">
                        <div class="sol-settings-rows">
                          <div
                            v-for="command in offerCommands"
                            :key="command.id"
                            :data-command-id="command.id"
                            class="space-y-2.5 px-3 py-3"
                          >
                            <div class="flex items-center gap-3">
                              <span
                                class="flex size-5 shrink-0 items-center justify-center text-muted-foreground"
                              >
                                <img
                                  v-if="command.iconUrl"
                                  :src="command.iconUrl"
                                  alt=""
                                  class="size-4 object-contain"
                                />
                                <component
                                  v-else
                                  :is="command.type === 'ui' ? AppWindow : Terminal"
                                  class="size-4"
                                />
                              </span>
                              <div
                                class="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1"
                              >
                                <span class="break-words text-sm font-medium">{{
                                  command.name
                                }}</span>
                                <span class="text-xs text-muted-foreground">{{
                                  t(
                                    command.type === "ui"
                                      ? "plugins.detail.uiCommand"
                                      : "plugins.detail.scriptCommand",
                                  )
                                }}</span>
                              </div>
                            </div>
                            <div
                              v-if="uniqueCommandMatches(command.matches).length"
                              class="flex flex-wrap gap-1.5"
                            >
                              <span
                                v-for="match in uniqueCommandMatches(command.matches)"
                                :key="
                                  match.type === 'keyword'
                                    ? `keyword:${match.value}`
                                    : `type:${match.type}`
                                "
                                class="rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground"
                                :class="match.type === 'keyword' ? 'font-mono text-foreground' : ''"
                              >
                                {{
                                  match.type === "keyword"
                                    ? match.value
                                    : t("plugins.market.match." + match.type)
                                }}
                              </span>
                            </div>
                          </div>
                        </div>
                      </div>
                    </div>
                    <p v-else class="text-sm text-muted-foreground">
                      {{ t("plugins.detail.noCommands") }}
                    </p>
                  </div>
                </ScrollArea>
              </TabsContent>
              <TabsContent
                value="permissions"
                force-mount
                class="min-h-0 flex-1 data-[state=inactive]:hidden"
              >
                <ScrollArea class="h-full">
                  <div class="mx-auto max-w-5xl px-5 pt-5 pb-5 @min-[760px]:px-6">
                    <SettingsGroup :level="3" :title="t('plugins.detail.permissions')">
                      <div class="sol-settings-block">
                        <div v-if="offerPermissions.length" class="flex flex-wrap gap-2">
                          <span
                            v-for="permission in offerPermissions"
                            :key="permission"
                            class="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 font-mono text-xs leading-4"
                            :class="
                              isHighRiskPermission(permission)
                                ? 'border-destructive/50 bg-destructive/10 text-destructive'
                                : 'border-border bg-accent'
                            "
                            >{{ permission
                            }}<span
                              v-if="isHighRiskPermission(permission)"
                              class="font-sans text-[10px] font-medium"
                              >{{ t("plugins.permissions.highRiskBadge") }}</span
                            ></span
                          >
                        </div>
                        <p v-else class="text-sm text-muted-foreground">
                          {{ t("plugins.detail.noPermissions") }}
                        </p>
                      </div>
                      <div v-if="offerHttpScopes.length" class="sol-settings-block">
                        <PluginHttpScopes :scopes="offerHttpScopes" />
                      </div>
                    </SettingsGroup>
                  </div>
                </ScrollArea>
              </TabsContent>
            </Tabs>
          </article>
          <div
            v-else
            class="flex min-h-64 flex-1 flex-col items-center justify-center gap-3 text-center text-muted-foreground"
          >
            <Package class="size-9 opacity-50" />
            <p class="text-sm">{{ t(query ? "plugins.market.empty" : "plugins.empty") }}</p>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>
