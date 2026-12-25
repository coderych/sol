<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, toRaw, watch } from "vue";
import {
  PhAppWindow as AppWindow,
  PhArrowCircleUp as UpdateIcon,
  PhArrowClockwise,
  PhCheckCircle,
  PhFolderOpen as FolderOpen,
  PhGear,
  PhProhibit,
  PhPackage as PackageOpen,
  PhMagnifyingGlass as Search,
  PhPlay as Play,
  PhSlidersHorizontal,
  PhTerminalWindow as Terminal,
} from "@phosphor-icons/vue";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  ScrollArea,
  Switch,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from "@sol/ui";
import type {
  PluginCommand,
  PluginHttpScope,
  PluginInstallDraft,
  PluginMarketOffer,
  PluginSummary,
} from "@sol/core";
import EntityIcon from "@/components/EntityIcon.vue";
import PluginSettingsPanel from "@/components/PluginSettingsPanel.vue";
import PluginHttpScopes from "@/components/PluginHttpScopes.vue";
import PluginMarket from "@/components/PluginMarket.vue";
import SettingsGroup from "@/components/settings/SettingsGroup.vue";
import { asHostError, host, listenHost } from "@/lib/host";
import {
  approveStandardPermissions,
  bulkEnableTargets,
  isHighRiskPermission,
  splitPermissions,
} from "@/lib/plugins-manager";
import { compareVersions, isNewerVersion } from "@/lib/plugin-version";
import { uniqueCommandMatches } from "@/lib/command-tags";
import { useI18n } from "@/composables/use-i18n";
import { useSettings } from "@/composables/use-settings";

const props = defineProps<{ settingsPluginId?: string | null; active: boolean }>();
const market = ref<InstanceType<typeof PluginMarket> | null>(null);
const { t } = useI18n();
const settingsStore = useSettings();
function sourceName(plugin: PluginSummary): string {
  if (plugin.development) return t("plugins.development");
  return plugin.source
    ? (settingsStore.snapshot.value?.value.pluginSources.find(
        (source) => source.id === plugin.source,
      )?.name ?? plugin.source)
    : t("plugins.market.local");
}
const plugins = shallowRef<PluginSummary[]>([]);
const draft = ref<PluginInstallDraft | null>(null);
const approved = ref<string[]>([]);
const busy = ref(false);
type DetailTab = "description" | "changelog" | "commands" | "settings" | "permissions";
const detailTab = ref<DetailTab>(props.settingsPluginId ? "settings" : "description");
function setDetailTab(value: string | number): void {
  detailTab.value = String(value) as DetailTab;
}
function effectiveDetailTab(plugin: PluginSummary): DetailTab {
  if (
    detailTab.value === "settings" &&
    (plugin.uninstallPending || plugin.incompatible || plugin.broken)
  ) {
    return "description";
  }
  if (detailTab.value === "commands" && plugin.uninstallPending) {
    return "description";
  }
  return detailTab.value;
}
const uninstalling = ref<PluginSummary | null>(null);
const removeData = ref(false);
type VersionChoice = {
  offers: PluginMarketOffer[];
  currentVersion?: string;
  selectedOfferId?: string;
  select: (offer: PluginMarketOffer) => void;
};
const versionPicker = shallowRef<VersionChoice | null>(null);
let versionTrigger: HTMLElement | null = null;
const versionQuery = ref("");
const versionIndex = ref(0);
const versionSearch = ref<HTMLInputElement | null>(null);
const visibleOffers = computed(() => {
  const query = versionQuery.value.trim().toLowerCase();
  return (versionPicker.value?.offers ?? []).filter((offer) =>
    query
      ? `${offer.version} ${marketSourceName(offer.sourceId)}`.toLowerCase().includes(query)
      : true,
  );
});
watch(versionQuery, () => {
  versionIndex.value = 0;
});
let unlisten: (() => void) | undefined;
let unlistenHidden: (() => void) | undefined;
let unlistenRunning: (() => void) | undefined;
let disposed = false;
function reportError(cause: unknown): void {
  const message = cause instanceof Error ? cause.message : String(cause);
  if (message) void host.notifyError(message).catch(() => {});
}

function closeTransientDialogs(): void {
  versionPicker.value = null;
  versionTrigger = null;
  uninstalling.value = null;
  if (draft.value) void discard();
}
let refreshSeq = 0;
async function refresh(): Promise<void> {
  const seq = ++refreshSeq;
  const list = await host.pluginsList();
  if (!disposed && seq === refreshSeq) {
    plugins.value = list;
  }
}
watch(
  () => props.active,
  (active) => {
    if (active) void refresh().catch(reportError);
    else closeTransientDialogs();
  },
);
async function perform(action: () => Promise<void>): Promise<void> {
  busy.value = true;
  try {
    await action();
    await refresh();
  } catch (cause) {
    reportError(asHostError(cause).message);
  } finally {
    busy.value = false;
  }
}
async function choose(directory: boolean): Promise<void> {
  await perform(async () => {
    const path = await host.pluginsPick(directory);
    if (path) {
      await discard();
      draft.value = await host.pluginsPrepare(path);
      approved.value = [];
    }
  });
}
async function discard(): Promise<void> {
  if (draft.value) await host.pluginsDiscard(draft.value.token);
  draft.value = null;
}
async function marketPrepared(next: PluginInstallDraft): Promise<void> {
  await perform(async () => {
    try {
      await discard();
    } catch (cause) {
      await host.pluginsDiscard(next.token);
      throw cause;
    }
    draft.value = next;
    approved.value = [];
  });
}
async function install(): Promise<void> {
  const current = draft.value;
  if (current)
    await perform(async () => {
      await host.pluginsInstall(current.token, approved.value);
      draft.value = null;
    });
}
defineExpose({ reviewDraft: marketPrepared });
async function uninstall(): Promise<void> {
  const current = uninstalling.value;
  if (current)
    await perform(async () => {
      await host.pluginsUninstall(current.id, removeData.value);
      uninstalling.value = null;
    });
}
async function retryUninstall(plugin: PluginSummary): Promise<void> {
  const pending = plugin.uninstallPending;
  if (pending) await perform(() => host.pluginsUninstall(plugin.id, pending.removeData));
}
async function toggle(plugin: PluginSummary): Promise<void> {
  await perform(() => host.pluginsEnable(plugin.id, !plugin.enabled));
}
function marketSourceName(id: string): string {
  return (
    settingsStore.snapshot.value?.value.pluginSources.find((source) => source.id === id)?.name ?? id
  );
}
function changelogOffers(offers: PluginMarketOffer[]): PluginMarketOffer[] {
  return [...offers]
    .filter((offer) => Boolean(offer.changelog?.trim()))
    .sort((left, right) => compareVersions(right.version, left.version));
}
function hasOtherVersion(plugin: PluginSummary, offers: PluginMarketOffer[]): boolean {
  return offers.some((offer) => offer.version !== plugin.version);
}
function hasUpdate(plugin: PluginSummary, offers: PluginMarketOffer[]): boolean {
  return offers.some((offer) => isNewerVersion(offer.version, plugin.version));
}
function updateLabel(plugin: PluginSummary, offers: PluginMarketOffer[]): string {
  const target = offers.find((offer) => isNewerVersion(offer.version, plugin.version));
  return target ? t("plugins.update.to", { version: target.version }) : t("plugins.update.choose");
}
function openUpdate(plugin: PluginSummary, offers: PluginMarketOffer[]): void {
  openVersions({
    offers,
    currentVersion: plugin.version,
    select: (offer) => void prepareOffer(offer.offerId),
  });
}
function openVersions(choice: VersionChoice): void {
  versionTrigger = document.activeElement as HTMLElement | null;
  versionPicker.value = choice;
  versionQuery.value = "";
  versionIndex.value = 0;
  void nextTick(() => versionSearch.value?.focus());
}
function closeVersions(): void {
  versionPicker.value = null;
  versionTrigger?.focus();
  versionTrigger = null;
}
function onVersionKeydown(event: KeyboardEvent): void {
  if (event.isComposing || !visibleOffers.value.length) return;
  if (event.key === "ArrowDown") {
    event.preventDefault();
    versionIndex.value = (versionIndex.value + 1) % visibleOffers.value.length;
  } else if (event.key === "ArrowUp") {
    event.preventDefault();
    versionIndex.value =
      (versionIndex.value - 1 + visibleOffers.value.length) % visibleOffers.value.length;
  } else if (event.key === "Enter") {
    event.preventDefault();
    const offer = visibleOffers.value[versionIndex.value];
    if (offer) selectVersion(offer);
  }
}
function isLatest(offer: PluginMarketOffer): boolean {
  const current = versionPicker.value?.currentVersion;
  const latest = versionPicker.value?.offers.find(
    (item) => !current || isNewerVersion(item.version, current),
  );
  return latest?.offerId === offer.offerId;
}
function selectVersion(offer: PluginMarketOffer): void {
  const choice = versionPicker.value;
  closeVersions();
  choice?.select(offer);
}
async function prepareOffer(offerId: string): Promise<void> {
  try {
    const next = await host.pluginsMarketPrepare(offerId);
    await marketPrepared(next);
  } catch (cause) {
    reportError(asHostError(cause).message);
  }
}
async function reinstall(plugin: PluginSummary, offers: PluginMarketOffer[]): Promise<void> {
  const latest = offers.reduce<PluginMarketOffer | null>(
    (best, offer) => (!best || compareVersions(offer.version, best.version) > 0 ? offer : best),
    null,
  );
  if (latest) await prepareOffer(latest.offerId);
}
const draftPermissionGroups = computed(() => splitPermissions(draft.value?.permissions ?? []));
const hasUnapprovedHighRisk = computed(() =>
  draftPermissionGroups.value.highRisk.some((permission) => !approved.value.includes(permission)),
);
async function approveAll(): Promise<void> {
  if (!draft.value) return;
  approved.value = approveStandardPermissions(draft.value.permissions, approved.value);
  if (hasUnapprovedHighRisk.value) return;
  await install();
}
async function refreshMarket(): Promise<void> {
  await market.value?.refresh();
}

async function setAllEnabled(enabled: boolean): Promise<void> {
  const targets = bulkEnableTargets(plugins.value, enabled);
  if (!targets.length) return;
  await perform(async () => {
    for (const plugin of targets) await host.pluginsEnable(plugin.id, enabled);
  });
}

async function updateAll(): Promise<void> {
  busy.value = true;
  const failures: string[] = [];
  try {
    const snapshot = await host.pluginsMarket(true);
    for (const plugin of plugins.value) {
      if (plugin.uninstallPending || !plugin.source) continue;
      const offers =
        snapshot.plugins
          .find((entry) => entry.id === plugin.id)
          ?.offers.filter((offer) => offer.sourceId === plugin.source) ?? [];
      let newest: PluginMarketOffer | undefined;
      for (const offer of offers) {
        if (!newest || compareVersions(offer.version, newest.version) > 0) newest = offer;
      }
      if (!newest || !isNewerVersion(newest.version, plugin.version)) continue;
      let token: string | undefined;
      try {
        const prepared = await host.pluginsMarketPrepare(newest.offerId);
        token = prepared.token;
        if (!prepared.permissions.every((permission) => plugin.permissions.includes(permission))) {
          failures.push(t("plugins.updatePermissionRequired", { name: plugin.name }));
          continue;
        }
        await host.pluginsInstall(prepared.token, prepared.permissions);
        token = undefined;
      } catch (cause) {
        failures.push(`${plugin.name}: ${asHostError(cause).message}`);
      } finally {
        if (token) await host.pluginsDiscard(token).catch(() => {});
      }
    }
    await refresh();
    if (failures.length) reportError(t("plugins.updatePartial", { failures: failures.join("; ") }));
  } catch (cause) {
    reportError(asHostError(cause).message);
  } finally {
    busy.value = false;
  }
}
async function openPlugin(plugin: PluginSummary): Promise<void> {
  const command = plugin.commands.find((command) => command.type === "ui" && enabled(command));
  if (command)
    await perform(async () => {
      await host.pluginsRun(command.id);
    });
}
async function stopPlugin(plugin: PluginSummary): Promise<void> {
  await perform(() => host.pluginsStop(plugin.id));
}
const stopping = ref<PluginSummary | null>(null);
/** 确认动作先于弹窗关闭触发；用独立引用保留待结束插件，避免被关闭回调清空。 */
const pendingStop = shallowRef<PluginSummary | null>(null);
function requestStop(plugin: PluginSummary): void {
  if (!plugin.running) return;
  pendingStop.value = plugin;
  stopping.value = plugin;
}
async function confirmStop(): Promise<void> {
  const plugin = pendingStop.value;
  pendingStop.value = null;
  stopping.value = null;
  if (plugin) await stopPlugin(plugin);
}
async function authorizeHttp(plugin: PluginSummary): Promise<void> {
  await perform(() => host.pluginHttpAuthorize(plugin.id));
}
function enabled(command: PluginCommand): boolean {
  return settingsStore.snapshot.value?.value.commandPreferences[command.id]?.enabled !== false;
}
async function changeCommand(command: PluginCommand): Promise<void> {
  await perform(async () => {
    await settingsStore.ensureLoaded();
    const current = settingsStore.snapshot.value;
    if (!current) throw settingsStore.error.value ?? new Error(t("plugins.settingsChanged"));
    const value = structuredClone(toRaw(current.value));
    value.commandPreferences[command.id] = {
      ...value.commandPreferences[command.id],
      enabled: !enabled(command),
      minimizeTo: value.commandPreferences[command.id]?.minimizeTo ?? "inherit",
    };
    await settingsStore.save(value, current.revision);
  });
}
onMounted(async () => {
  await settingsStore.ensureLoaded();
  if (disposed) return;
  await perform(refresh);
  if (disposed) return;
  const stopChanged = await listenHost("plugins:changed", () => {
    void refresh().catch(reportError);
  });
  if (disposed) {
    stopChanged();
    return;
  }
  unlisten = stopChanged;
  const stopRunning = await listenHost<string[]>("plugins:sessions", (ids) => {
    const running = new Set(ids ?? []);
    plugins.value = plugins.value.map((plugin) => ({
      ...plugin,
      running: running.has(plugin.id),
    }));
  });
  if (disposed) {
    stopRunning();
    return;
  }
  unlistenRunning = stopRunning;
  const stopHidden = await listenHost("window:hidden", closeTransientDialogs);
  if (disposed) {
    stopHidden();
    return;
  }
  unlistenHidden = stopHidden;
});
onBeforeUnmount(() => {
  disposed = true;
  unlisten?.();
  unlistenHidden?.();
  unlistenRunning?.();
  if (draft.value) void host.pluginsDiscard(draft.value.token).catch(() => {});
});
</script>

<template>
  <section class="flex h-full min-w-0 flex-col bg-background" :aria-label="t('plugins.title')">
    <PluginMarket
      :installed="plugins"
      ref="market"
      :installing="busy"
      :initial-plugin-id="settingsPluginId"
      @prepared="marketPrepared"
      @stop-running="requestStop"
      @choose-version="openVersions"
    >
      <template #actions="{ openSources }">
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <Button
              variant="outline"
              size="icon-sm"
              :aria-label="t('plugins.settings')"
              :title="t('plugins.settings')"
              :disabled="busy"
            >
              <PhGear class="size-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" class="min-w-52 border border-border">
            <DropdownMenuItem @select="openSources">
              <PhSlidersHorizontal class="size-4 text-muted-foreground" />{{
                t("plugins.sources.title")
              }}
            </DropdownMenuItem>
            <DropdownMenuItem :disabled="busy" @select="refreshMarket">
              <PhArrowClockwise class="size-4 text-muted-foreground" />{{
                t("plugins.market.refresh")
              }}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem :disabled="busy || !plugins.length" @select="setAllEnabled(false)">
              <PhProhibit class="size-4 text-muted-foreground" />{{ t("plugins.disableAll") }}
            </DropdownMenuItem>
            <DropdownMenuItem :disabled="busy || !plugins.length" @select="setAllEnabled(true)">
              <PhCheckCircle class="size-4 text-muted-foreground" />{{ t("plugins.enableAll") }}
            </DropdownMenuItem>
            <DropdownMenuItem :disabled="busy || !plugins.length" @select="updateAll">
              <UpdateIcon class="size-4 text-muted-foreground" />{{ t("plugins.updateAll") }}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem :disabled="busy" @select="choose(false)">
              <PackageOpen class="size-4 text-muted-foreground" />{{ t("plugins.install") }}
            </DropdownMenuItem>
            <DropdownMenuItem :disabled="busy" @select="choose(true)">
              <FolderOpen class="size-4 text-muted-foreground" />{{ t("plugins.import") }}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </template>
      <template #installed="{ plugin, offers }">
        <article
          :key="plugin.id"
          :id="`plugin-card-${plugin.id}`"
          class="flex h-full min-h-0 flex-col"
        >
          <div
            class="mx-auto grid w-full max-w-5xl shrink-0 grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 gap-y-1 px-5 pt-5 @min-[760px]:px-6"
          >
            <EntityIcon kind="asset" :src="plugin.iconUrl" :alt="plugin.name" :size="36" />
            <div class="flex min-w-0 items-center gap-3">
              <div class="flex min-w-0 flex-1 items-center gap-2">
                <h2 class="truncate text-base font-semibold" :title="plugin.name">
                  {{ plugin.name }}
                </h2>
                <span
                  v-if="plugin.development"
                  class="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-xs font-medium text-amber-600 dark:text-amber-400"
                  :title="t('plugins.dev')"
                  >DEV</span
                >
                <button
                  v-if="offers.length"
                  type="button"
                  class="inline-flex shrink-0 items-center gap-1 rounded-md border border-border px-2 py-0.5 text-xs text-muted-foreground hover:bg-hover-background hover:text-foreground"
                  :aria-label="updateLabel(plugin, offers)"
                  aria-haspopup="listbox"
                  @click="openUpdate(plugin, offers)"
                >
                  {{ plugin.version }}
                  <UpdateIcon v-if="hasUpdate(plugin, offers)" class="size-3.5 text-primary" />
                </button>
                <span v-else class="shrink-0 text-xs text-muted-foreground">{{
                  plugin.version
                }}</span>
                <button
                  v-if="plugin.running"
                  type="button"
                  class="inline-flex shrink-0 items-center gap-1 rounded-md border border-emerald-500/30 bg-emerald-500/10 px-2 py-0.5 text-xs leading-none whitespace-nowrap text-emerald-600 hover:border-emerald-500/60 dark:text-emerald-400"
                  :title="t('plugins.stop')"
                  :aria-label="t('plugins.running')"
                  @click="requestStop(plugin)"
                >
                  <span class="size-1.5 rounded-full bg-emerald-500" aria-hidden="true" />
                  {{ t("plugins.running") }}
                </button>
                <span
                  v-if="plugin.incompatible"
                  class="shrink-0 rounded-md border border-destructive/40 bg-destructive/10 px-2 py-0.5 text-xs leading-none whitespace-nowrap text-destructive"
                  >{{ t("plugins.incompatible") }}</span
                >
                <span
                  v-else-if="plugin.broken"
                  class="shrink-0 rounded-md border border-destructive/40 bg-destructive/10 px-2 py-0.5 text-xs leading-none whitespace-nowrap text-destructive"
                  >{{ t("plugins.broken") }}</span
                >
              </div>
              <div v-if="!plugin.uninstallPending" class="flex shrink-0 items-center gap-2">
                <Button
                  v-if="
                    plugin.enabled &&
                    plugin.commands.some((item) => item.type === 'ui' && enabled(item))
                  "
                  size="xs"
                  :disabled="busy"
                  @click="openPlugin(plugin)"
                  ><Play class="size-3" />{{ t("plugins.market.open") }}</Button
                >
                <Button
                  v-if="!plugin.broken"
                  variant="outline"
                  size="xs"
                  :disabled="busy"
                  @click="toggle(plugin)"
                  >{{ t(plugin.enabled ? "plugins.disable" : "plugins.enable") }}</Button
                >
                <Button
                  v-if="plugin.broken"
                  variant="outline"
                  size="xs"
                  :disabled="busy || !offers.length"
                  @click="reinstall(plugin, offers)"
                  ><UpdateIcon class="size-3" />{{ t("plugins.reinstall") }}</Button
                >
                <Button
                  variant="ghost"
                  size="xs"
                  @click="
                    uninstalling = plugin;
                    removeData = false;
                  "
                  >{{ t("plugins.uninstall") }}</Button
                >
              </div>
            </div>
            <p v-if="plugin.incompatible" role="alert" class="col-start-2 text-xs text-destructive">
              {{
                t("plugins.incompatibleReason", {
                  required: plugin.incompatible.required,
                  current: plugin.incompatible.current,
                })
              }}
            </p>
            <p v-else-if="plugin.broken" role="alert" class="col-start-2 text-xs text-destructive">
              {{ plugin.broken.message || t("plugins.brokenReason") }}
            </p>
          </div>
          <Tabs
            :key="plugin.id"
            :model-value="effectiveDetailTab(plugin)"
            class="mt-5 min-h-0 flex-1 gap-0"
            @update:model-value="setDetailTab"
          >
            <div class="mx-auto w-full max-w-5xl shrink-0 px-5 @min-[760px]:px-6">
              <TabsList :aria-label="t('plugins.market.details')">
                <TabsTrigger value="description">{{ t("plugins.market.description") }}</TabsTrigger>
                <TabsTrigger value="changelog">{{ t("plugins.market.changelog") }}</TabsTrigger>
                <TabsTrigger value="commands" :disabled="!!plugin.uninstallPending">{{
                  t("plugins.detail.commands")
                }}</TabsTrigger>
                <TabsTrigger
                  v-if="!plugin.uninstallPending && !plugin.incompatible && !plugin.broken"
                  value="settings"
                  >{{ t("plugins.detail.settings") }}</TabsTrigger
                >
                <TabsTrigger value="permissions">{{ t("plugins.detail.permissions") }}</TabsTrigger>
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
                    {{ plugin.description || t("plugins.detail.noDescription") }}
                  </p>
                  <SettingsGroup
                    :level="3"
                    :title="t('plugins.detail.info')"
                    :aria-label="t('plugins.detail.info')"
                  >
                    <div class="sol-settings-row flex items-center justify-between gap-4">
                      <span class="shrink-0 text-sm text-muted-foreground">{{
                        t("plugins.market.source")
                      }}</span>
                      <span class="min-w-0 break-all text-right text-xs">{{
                        sourceName(plugin)
                      }}</span>
                    </div>
                    <div class="sol-settings-row flex items-center justify-between gap-4">
                      <span class="shrink-0 text-sm text-muted-foreground">{{
                        t("plugins.market.identifier")
                      }}</span>
                      <span class="min-w-0 break-all text-right text-xs text-muted-foreground">{{
                        plugin.id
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
                  <SettingsGroup :level="3" :title="plugin.version">
                    <template #actions>
                      <span
                        class="mt-0.5 shrink-0 rounded-full border border-border px-1.5 py-0.5 text-xs leading-none text-muted-foreground"
                        >{{ t("plugins.market.installed") }}</span
                      >
                    </template>
                    <div class="sol-settings-block">
                      <p class="whitespace-pre-line text-sm leading-7 text-muted-foreground">
                        {{ plugin.changelog || t("plugins.market.noChangelog") }}
                      </p>
                    </div>
                  </SettingsGroup>
                  <SettingsGroup
                    :level="3"
                    v-for="offer in changelogOffers(offers).filter(
                      (item) => item.version !== plugin.version,
                    )"
                    :key="offer.offerId"
                    :title="offer.version"
                    :description="marketSourceName(offer.sourceId)"
                  >
                    <div class="sol-settings-block">
                      <p class="whitespace-pre-line text-sm leading-7 text-muted-foreground">
                        {{ offer.changelog }}
                      </p>
                    </div>
                  </SettingsGroup>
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
                  <div class="sol-settings-group-card">
                    <div class="sol-settings-group-body">
                      <div class="sol-settings-rows">
                        <div
                          v-for="command in plugin.commands"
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
                            <div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1">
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
                            <Switch
                              :model-value="enabled(command)"
                              :aria-label="
                                t('plugins.detail.commandEnabled', { name: command.name })
                              "
                              :disabled="busy"
                              @update:model-value="changeCommand(command)"
                            />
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
                </div>
              </ScrollArea>
            </TabsContent>
            <TabsContent
              v-if="!plugin.uninstallPending && !plugin.incompatible && !plugin.broken"
              value="settings"
              force-mount
              class="min-h-0 flex-1 data-[state=inactive]:hidden"
            >
              <ScrollArea class="h-full">
                <div class="mx-auto max-w-5xl px-5 pt-5 pb-5 @min-[760px]:px-6">
                  <PluginSettingsPanel
                    v-if="effectiveDetailTab(plugin) === 'settings'"
                    :plugin="plugin"
                    :disabled="busy"
                    @saved="refresh().catch(reportError)"
                  />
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
                      <div v-if="plugin.permissions.length" class="flex flex-wrap gap-2">
                        <span
                          v-for="permission in plugin.permissions"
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
                    <div v-if="plugin.http" class="sol-settings-block space-y-2">
                      <PluginHttpScopes :scopes="plugin.http.scopes" />
                      <p class="text-xs text-muted-foreground">
                        {{
                          t(
                            plugin.http.authorized
                              ? "plugins.httpAuthorized"
                              : "plugins.httpPending",
                          )
                        }}
                      </p>
                      <p v-if="plugin.http.error" role="alert" class="text-sm text-destructive">
                        {{ plugin.http.error }}
                      </p>
                      <Button
                        variant="outline"
                        size="sm"
                        :disabled="busy"
                        @click="authorizeHttp(plugin)"
                        >{{ t("plugins.httpAuthorize") }}</Button
                      >
                    </div>
                  </SettingsGroup>
                </div>
              </ScrollArea>
            </TabsContent>
          </Tabs>
          <div
            v-if="plugin.uninstallPending"
            class="mx-auto mt-3 w-full max-w-5xl shrink-0 space-y-2 px-5 pb-5 @min-[760px]:px-6"
          >
            <p role="alert" class="text-sm text-destructive">{{ plugin.uninstallPending.error }}</p>
            <Button variant="outline" size="sm" :disabled="busy" @click="retryUninstall(plugin)">{{
              t("plugins.retryUninstall")
            }}</Button>
          </div>
        </article>
      </template>
    </PluginMarket>
    <div
      v-if="versionPicker"
      class="fixed inset-px z-[60] rounded-xl bg-black/40 backdrop-blur-sm"
      @click="closeVersions"
    />
    <div
      v-if="versionPicker"
      class="fixed top-[12%] left-1/2 z-[70] w-[min(640px,calc(100vw-2rem))] -translate-x-1/2 overflow-hidden rounded-xl border border-border bg-popover text-popover-foreground shadow-[var(--shadow-dialog)]"
      @keydown.esc.stop.prevent="closeVersions"
    >
      <div class="flex items-center gap-2 border-b border-border px-4 py-2">
        <Search class="size-4 shrink-0 text-muted-foreground" />
        <input
          ref="versionSearch"
          v-model="versionQuery"
          data-sol-search-input
          class="h-8 w-full border-0 bg-transparent text-sm outline-none placeholder:text-muted-foreground"
          :placeholder="t('plugins.version.search')"
          :aria-label="t('plugins.version.search')"
          @keydown="onVersionKeydown"
        />
      </div>
      <ScrollArea class="max-h-[min(420px,55vh)]">
        <div role="listbox" :aria-label="t('plugins.version.title')" class="p-1.5">
          <button
            v-for="(offer, index) in visibleOffers"
            :key="offer.offerId"
            type="button"
            role="option"
            :aria-selected="index === versionIndex"
            class="flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left text-sm"
            :class="
              index === versionIndex
                ? 'bg-accent text-foreground'
                : 'text-muted-foreground hover:bg-hover-background'
            "
            @mouseenter="versionIndex = index"
            @click="selectVersion(offer)"
          >
            <span class="font-mono text-xs font-medium">{{ offer.version }}</span>
            <span class="min-w-0 flex-1 truncate text-xs">{{
              marketSourceName(offer.sourceId)
            }}</span>
            <span
              v-if="
                offer.version === versionPicker.currentVersion ||
                offer.offerId === versionPicker.selectedOfferId
              "
              class="shrink-0 rounded-full border border-border px-1.5 py-0.5 text-xs"
              >{{ t("plugins.version.current") }}</span
            >
            <span
              v-else-if="isLatest(offer)"
              class="shrink-0 rounded-full bg-primary px-1.5 py-0.5 text-xs text-primary-foreground"
              >{{ t("plugins.version.latest") }}</span
            >
          </button>
          <p v-if="!visibleOffers.length" class="px-3 py-2 text-sm text-muted-foreground">
            {{ t("plugins.version.empty") }}
          </p>
        </div>
      </ScrollArea>
    </div>
    <Dialog
      :open="!!draft"
      @update:open="
        (open) => {
          if (!open && draft) void perform(discard);
        }
      "
    >
      <DialogContent class="flex max-h-[85vh] flex-col sm:max-w-lg">
        <DialogHeader class="flex-row flex-wrap items-baseline gap-x-2 gap-y-0">
          <DialogTitle>{{ t("plugins.install.title") }}</DialogTitle>
          <DialogDescription v-if="draft" class="flex flex-wrap items-baseline gap-x-2">
            <span>{{ draft.name }}</span>
            <span class="text-xs">{{ draft.version }}</span>
          </DialogDescription>
        </DialogHeader>
        <div v-if="draft" class="flex min-h-0 flex-1 flex-col gap-4">
          <ScrollArea class="min-h-0 flex-auto">
            <div class="space-y-4 pr-1">
              <div class="flex items-start gap-3 rounded-xl bg-muted/50 p-3">
                <EntityIcon kind="asset" :src="draft.icon" :size="36" />
                <div class="min-w-0 flex-1 space-y-1">
                  <p class="truncate text-sm font-medium">
                    {{ draft.source?.name ?? t("plugins.market.local") }}
                  </p>
                  <p
                    v-if="draft.source"
                    class="truncate font-mono text-xs text-muted-foreground"
                    :title="draft.source.url"
                  >
                    {{ draft.source.url }}
                  </p>
                  <p class="break-all font-mono text-xs text-muted-foreground">
                    SHA-256 {{ draft.digest }}
                  </p>
                </div>
              </div>
              <div v-if="draft.scopes?.http" class="border-t border-border pt-3">
                <PluginHttpScopes :scopes="draft.scopes.http as unknown as PluginHttpScope[]" />
              </div>
              <div v-if="draft.commands?.length" class="space-y-2 border-t border-border pt-3">
                <p class="flex items-center gap-2 text-xs font-medium text-muted-foreground">
                  {{ t("plugins.commandScopes") }}
                  <span class="rounded-full border border-border px-1.5 py-px text-xs">{{
                    draft.commands.length
                  }}</span>
                </p>
                <div class="flex flex-wrap gap-2">
                  <span
                    v-for="command in draft.commands"
                    :key="command.id"
                    :title="command.id"
                    class="rounded-md border border-border bg-accent px-2 py-0.5 text-xs leading-4"
                    >{{ command.name }}</span
                  >
                </div>
              </div>
              <div v-if="draft.permissions.length" class="space-y-3 border-t border-border pt-3">
                <div v-if="draftPermissionGroups.standard.length" class="space-y-2">
                  <p class="flex items-center gap-2 text-xs font-medium text-muted-foreground">
                    {{ t("plugins.detail.permissions") }}
                    <span class="rounded-full border border-border px-1.5 py-px text-xs">{{
                      draftPermissionGroups.standard.length
                    }}</span>
                  </p>
                  <div class="flex flex-wrap gap-2">
                    <label
                      v-for="permission in draftPermissionGroups.standard"
                      :key="permission"
                      class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-2 py-1 text-xs leading-4"
                      :class="
                        approved.includes(permission)
                          ? 'border-primary bg-accent text-foreground'
                          : 'border-border text-muted-foreground'
                      "
                    >
                      <input
                        v-model="approved"
                        type="checkbox"
                        :value="permission"
                        class="size-3.5 shrink-0 accent-primary"
                      />
                      <span class="min-w-0 break-all font-mono">{{ permission }}</span>
                    </label>
                  </div>
                </div>
                <div
                  v-if="draftPermissionGroups.highRisk.length"
                  class="space-y-2 rounded-md border border-destructive/50 bg-destructive/5 p-2.5"
                >
                  <p class="flex items-center gap-2 text-xs font-semibold text-destructive">
                    {{ t("plugins.permissions.highRiskTitle") }}
                    <span class="rounded-full border border-destructive/40 px-1.5 py-px text-xs">{{
                      draftPermissionGroups.highRisk.length
                    }}</span>
                  </p>
                  <p class="text-xs text-muted-foreground">
                    {{ t("plugins.permissions.highRiskHint") }}
                  </p>
                  <div class="flex flex-wrap gap-2">
                    <label
                      v-for="permission in draftPermissionGroups.highRisk"
                      :key="permission"
                      class="inline-flex cursor-pointer items-center gap-2 rounded-md border px-2 py-1 text-xs leading-4"
                      :class="
                        approved.includes(permission)
                          ? 'border-destructive bg-destructive/15 text-destructive'
                          : 'border-destructive/40 bg-background text-foreground'
                      "
                    >
                      <input
                        v-model="approved"
                        type="checkbox"
                        :value="permission"
                        class="size-3.5 shrink-0 accent-destructive"
                      />
                      <span class="min-w-0 break-all font-mono font-medium">{{ permission }}</span>
                    </label>
                  </div>
                </div>
              </div>
            </div>
          </ScrollArea>
          <DialogFooter class="shrink-0 gap-2 pt-2">
            <Button size="sm" :disabled="busy" @click="approveAll">{{
              t(
                hasUnapprovedHighRisk
                  ? "plugins.permissions.approveStandardOnly"
                  : "plugins.approveAll",
              )
            }}</Button>
            <Button size="sm" variant="outline" :disabled="busy" @click="install">{{
              t("plugins.confirmInstall")
            }}</Button>
            <Button size="sm" variant="ghost" :disabled="busy" @click="perform(discard)">{{
              t("plugins.cancel")
            }}</Button>
          </DialogFooter>
        </div>
      </DialogContent>
    </Dialog>
    <Dialog
      :open="!!uninstalling"
      @update:open="
        (open) => {
          if (!open) uninstalling = null;
        }
      "
    >
      <DialogContent class="sm:max-w-md">
        <DialogHeader class="flex-row flex-wrap items-baseline gap-x-2 gap-y-0">
          <DialogTitle>{{ t("plugins.uninstall.title") }}</DialogTitle>
          <DialogDescription v-if="uninstalling">
            {{ t("plugins.confirmUninstall", { name: uninstalling.name }) }}
          </DialogDescription>
        </DialogHeader>
        <div class="space-y-4">
          <label class="flex items-center gap-2 text-sm"
            ><input v-model="removeData" type="checkbox" />{{ t("plugins.removeData") }}</label
          >
          <DialogFooter class="shrink-0 gap-2 pt-2">
            <Button size="sm" :disabled="busy" @click="uninstall">{{
              t("plugins.uninstall")
            }}</Button>
            <Button size="sm" variant="outline" @click="uninstalling = null">{{
              t("plugins.cancel")
            }}</Button>
          </DialogFooter>
        </div>
      </DialogContent>
    </Dialog>
    <AlertDialog
      :open="!!stopping"
      @update:open="
        (open) => {
          if (!open) stopping = null;
        }
      "
    >
      <AlertDialogContent class="sm:max-w-md">
        <AlertDialogHeader>
          <AlertDialogTitle>{{ t("plugins.stopTitle") }}</AlertDialogTitle>
          <AlertDialogDescription>{{
            t("plugins.stopDescription", { name: stopping?.name ?? "" })
          }}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{{ t("plugins.cancel") }}</AlertDialogCancel>
          <AlertDialogAction @click="confirmStop">{{ t("plugins.stop") }}</AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  </section>
</template>

<style scoped>
:deep([data-slot="switch"]) {
  border-color: var(--input);
}
</style>
