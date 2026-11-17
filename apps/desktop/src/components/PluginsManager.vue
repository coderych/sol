<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";
import {
  PhAppWindow as AppWindow,
  PhFolderOpen as FolderOpen,
  PhKeyboard as Keyboard,
  PhPackage as PackageOpen,
  PhPlus as Plus,
  PhPlay as Play,
  PhTerminalWindow as Terminal,
} from "@phosphor-icons/vue";
import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  ScrollArea,
  Switch,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from "@sol/ui";
import type { PluginHttpScope, PluginInstallDraft, PluginSummary, PluginCommand } from "@sol/core";
import PluginSettingsPanel from "@/components/PluginSettingsPanel.vue";
import PluginHttpScopes from "@/components/PluginHttpScopes.vue";
import PluginMarket from "@/components/PluginMarket.vue";
import { asHostError, host, listenHost } from "@/lib/host";
import { useI18n } from "@/composables/use-i18n";
import { useSettings } from "@/composables/use-settings";

const props = defineProps<{ settingsPluginId?: string | null; active: boolean }>();
const { t } = useI18n();
const settingsStore = useSettings();
function sourceName(plugin: PluginSummary): string {
  return plugin.source
    ? (settingsStore.snapshot.value?.value.pluginSources.find(
        (source) => source.id === plugin.source,
      )?.name ?? plugin.source)
    : t("plugins.market.local");
}
const preferred = computed(
  () => settingsStore.snapshot.value?.value.preferredTextSearchCommandId ?? null,
);
const preferredUnavailable = computed(
  () =>
    preferred.value &&
    !plugins.value.some(
      (plugin) =>
        plugin.enabled &&
        plugin.commands.some(
          (command) =>
            command.id === preferred.value && command.role === "text-search" && enabled(command),
        ),
    ),
);
const plugins = ref<PluginSummary[]>([]);
const draft = ref<PluginInstallDraft | null>(null);
const approved = ref<string[]>([]);
const busy = ref(false);
const error = ref("");
const settingsEditorId = ref(props.settingsPluginId ?? null);
const uninstalling = ref<PluginSummary | null>(null);
const removeData = ref(false);
let unlisten: (() => void) | undefined;
async function refresh(): Promise<void> {
  plugins.value = await host.pluginsList();
}
watch(
  () => props.active,
  (active) => {
    if (active) void refresh().catch((cause) => (error.value = asHostError(cause).message));
  },
);
async function perform(action: () => Promise<void>): Promise<void> {
  busy.value = true;
  error.value = "";
  try {
    await action();
    await refresh();
  } catch (cause) {
    error.value = asHostError(cause).message;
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
async function openPlugin(plugin: PluginSummary): Promise<void> {
  const commands = plugin.commands.filter(enabled);
  const command = commands.find((command) => command.type === "ui") ?? commands[0];
  if (command)
    await perform(async () => {
      await host.pluginsRun(command.id);
    });
}
async function authorizeHttp(plugin: PluginSummary): Promise<void> {
  await perform(() => host.pluginHttpAuthorize(plugin.id));
}
function enabled(command: PluginCommand): boolean {
  return settingsStore.snapshot.value?.value.commandPreferences[command.id]?.enabled !== false;
}
async function changeCommand(command: PluginCommand, prefer: boolean): Promise<void> {
  await perform(async () => {
    await settingsStore.ensureLoaded();
    const current = settingsStore.snapshot.value;
    if (!current) throw settingsStore.error.value ?? new Error(t("plugins.settingsChanged"));
    const value = structuredClone(toRaw(current.value));
    if (prefer)
      value.preferredTextSearchCommandId = preferred.value === command.id ? null : command.id;
    else value.commandPreferences[command.id] = { enabled: !enabled(command) };
    await settingsStore.save(value, current.revision);
  });
}
onMounted(async () => {
  await settingsStore.ensureLoaded();
  await perform(refresh);
  unlisten = await listenHost("plugins:changed", () => {
    void refresh();
  });
});
onBeforeUnmount(() => {
  unlisten?.();
  if (draft.value) void host.pluginsDiscard(draft.value.token);
});
</script>

<template>
  <section class="flex h-full min-w-0 flex-col bg-background" :aria-label="t('plugins.title')">
    <PluginMarket
      :installed="plugins"
      :installing="busy"
      :initial-plugin-id="settingsPluginId"
      @prepared="marketPrepared"
    >
      <template #actions>
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <Button
              variant="ghost"
              size="icon-sm"
              :aria-label="t('plugins.add')"
              :title="t('plugins.add')"
              :disabled="busy"
            >
              <Plus class="size-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" class="min-w-52 border border-border">
            <DropdownMenuItem :disabled="busy" @select="choose(false)">
              <PackageOpen class="size-4 text-muted-foreground" />{{ t("plugins.install") }}
            </DropdownMenuItem>
            <DropdownMenuItem :disabled="busy" @select="choose(true)">
              <FolderOpen class="size-4 text-muted-foreground" />{{ t("plugins.import") }}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </template>
      <template #notices>
        <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
        <p v-if="preferredUnavailable" role="status" class="text-sm text-muted-foreground">
          {{ t("plugins.preferredUnavailable") }}
        </p>
        <div v-if="draft" class="space-y-3 border-y border-border py-4">
          <p class="font-medium">
            {{ draft.name }} <span class="text-sm text-muted-foreground">{{ draft.version }}</span>
          </p>
          <p class="text-sm text-muted-foreground">{{ t("plugins.authorization") }}</p>
          <div class="space-y-1 break-all text-xs text-muted-foreground">
            <p>
              {{ t("plugins.market.source") }}:
              {{ draft.source?.name ?? t("plugins.market.local") }}
            </p>
            <p v-if="draft.source">{{ draft.source.url }}</p>
            <p>SHA-256: {{ draft.digest }}</p>
            <p v-if="draft.source">{{ t("plugins.market.trust") }}</p>
          </div>
          <PluginHttpScopes
            v-if="draft.scopes?.http"
            :scopes="draft.scopes.http as unknown as PluginHttpScope[]"
          />
          <div v-if="Array.isArray(draft.scopes?.commands)" class="space-y-2 text-sm">
            <p class="font-medium">{{ t("plugins.commandScopes") }}</p>
            <ScrollArea class="h-32" :aria-label="t('plugins.commandScopes')">
              <ul class="space-y-1">
                <li
                  v-for="commandId in draft.scopes.commands as string[]"
                  :key="commandId"
                  class="break-all font-mono text-xs text-muted-foreground"
                >
                  {{ commandId }}
                </li>
              </ul>
            </ScrollArea>
          </div>
          <label
            v-for="permission in draft.permissions"
            :key="permission"
            class="flex items-center gap-2 text-sm"
          >
            <input
              v-model="approved"
              type="checkbox"
              :value="permission"
              :disabled="permission === 'developer:manage'"
            />{{ permission }}
          </label>
          <div class="flex gap-2">
            <Button :disabled="busy" @click="install">{{ t("plugins.confirmInstall") }}</Button
            ><Button variant="outline" :disabled="busy" @click="perform(discard)">{{
              t("plugins.cancel")
            }}</Button>
          </div>
        </div>
        <div v-if="uninstalling" class="space-y-3 py-4">
          <p>{{ t("plugins.confirmUninstall", { name: uninstalling.name }) }}</p>
          <label class="flex items-center gap-2 text-sm"
            ><input v-model="removeData" type="checkbox" />{{ t("plugins.removeData") }}</label
          >
          <div class="flex gap-2">
            <Button :disabled="busy" @click="uninstall">{{ t("plugins.uninstall") }}</Button
            ><Button variant="outline" @click="uninstalling = null">{{
              t("plugins.cancel")
            }}</Button>
          </div>
        </div>
      </template>
      <template #installed="{ plugin }">
        <article :key="plugin.id" :id="`plugin-card-${plugin.id}`" class="space-y-6">
          <div class="space-y-4">
            <div class="flex items-center gap-3">
              <img :src="plugin.iconUrl" :alt="plugin.name" class="size-10 shrink-0 rounded-lg" />
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
                  <h2 class="text-xl font-semibold tracking-tight">{{ plugin.name }}</h2>
                  <span class="text-xs text-muted-foreground">{{ plugin.version }}</span>
                </div>
                <p class="mt-1 text-xs text-muted-foreground">
                  {{ sourceName(plugin) }} · {{ plugin.commands.length }}
                  {{ t("plugins.commands") }}
                </p>
              </div>
            </div>
            <div v-if="!plugin.uninstallPending" class="flex flex-wrap items-center gap-2">
              <Button
                v-if="plugin.enabled && plugin.commands.some(enabled)"
                size="xs"
                :disabled="busy"
                @click="openPlugin(plugin)"
                ><Play class="size-3" />{{ t("plugins.market.open") }}</Button
              >
              <Button variant="outline" size="xs" :disabled="busy" @click="toggle(plugin)">{{
                t(plugin.enabled ? "plugins.disable" : "plugins.enable")
              }}</Button>
              <Button
                v-if="!plugin.official"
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
          <Tabs
            :key="plugin.id"
            :default-value="settingsPluginId === plugin.id ? 'settings' : 'description'"
            class="gap-5"
            @update:model-value="(value) => value === 'settings' && (settingsEditorId = plugin.id)"
          >
            <TabsList :aria-label="t('plugins.market.details')">
              <TabsTrigger value="description">{{ t("plugins.market.description") }}</TabsTrigger>
              <TabsTrigger value="commands" :disabled="!!plugin.uninstallPending">{{
                t("plugins.detail.commands")
              }}</TabsTrigger>
              <TabsTrigger value="settings" :disabled="!!plugin.uninstallPending">{{
                t("plugins.detail.settings")
              }}</TabsTrigger>
              <TabsTrigger value="permissions">{{ t("plugins.detail.permissions") }}</TabsTrigger>
            </TabsList>
            <TabsContent
              value="description"
              force-mount
              class="space-y-6 data-[state=inactive]:hidden"
            >
              <section class="space-y-3" :aria-label="t('plugins.market.description')">
                <h3 class="border-b border-border pb-2 text-sm font-semibold">
                  {{ t("plugins.detail.introduction") }}
                </h3>
                <p class="whitespace-pre-line text-sm leading-7 text-muted-foreground">
                  {{ plugin.description || t("plugins.detail.noDescription") }}
                </p>
              </section>
              <section class="space-y-3" :aria-label="t('plugins.detail.info')">
                <h3 class="border-b border-border pb-2 text-sm font-semibold">
                  {{ t("plugins.detail.info") }}
                </h3>
                <dl class="text-xs">
                  <div class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-3">
                    <dt class="text-muted-foreground">{{ t("plugins.market.pluginVersion") }}</dt>
                    <dd>{{ plugin.version }}</dd>
                  </div>
                  <div class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-3">
                    <dt class="text-muted-foreground">{{ t("plugins.market.source") }}</dt>
                    <dd class="break-all text-right">{{ sourceName(plugin) }}</dd>
                  </div>
                  <div class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-3">
                    <dt class="text-muted-foreground">{{ t("plugins.market.identifier") }}</dt>
                    <dd class="break-all text-right text-muted-foreground">{{ plugin.id }}</dd>
                  </div>
                </dl>
              </section>
            </TabsContent>
            <TabsContent
              value="commands"
              force-mount
              class="space-y-6 data-[state=inactive]:hidden"
            >
              <section class="space-y-4">
                <div class="space-y-1 border-b border-border pb-3">
                  <div class="flex items-center justify-between gap-3">
                    <h3 class="text-sm font-semibold">{{ t("plugins.manageCommands") }}</h3>
                    <span class="text-xs text-muted-foreground"
                      >{{ plugin.commands.length }} {{ t("plugins.commands") }}</span
                    >
                  </div>
                  <p class="text-xs leading-5 text-muted-foreground">
                    {{ t("plugins.detail.commandsHint") }}
                  </p>
                </div>
                <div>
                  <div
                    v-for="command in plugin.commands"
                    :key="command.id"
                    :data-command-id="command.id"
                    class="space-y-2.5 py-4"
                  >
                    <div class="flex items-center gap-3">
                      <span
                        class="flex size-5 shrink-0 items-center justify-center text-muted-foreground"
                      >
                        <component
                          :is="command.type === 'ui' ? AppWindow : Terminal"
                          class="size-4"
                        />
                      </span>
                      <div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1">
                        <span class="break-words text-sm font-medium">{{ command.name }}</span>
                        <span class="text-[11px] text-muted-foreground">{{
                          t(
                            command.type === "ui"
                              ? "plugins.detail.uiCommand"
                              : "plugins.detail.scriptCommand",
                          )
                        }}</span>
                      </div>
                      <Switch
                        :model-value="enabled(command)"
                        :aria-label="t('plugins.detail.commandEnabled', { name: command.name })"
                        :disabled="busy"
                        @update:model-value="changeCommand(command, false)"
                      />
                    </div>
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <div class="flex flex-wrap gap-1.5">
                        <span
                          v-for="match in command.matches"
                          :key="JSON.stringify(match)"
                          class="rounded bg-muted/50 px-1.5 py-0.5 text-[11px] text-muted-foreground"
                          :class="match.type === 'keyword' ? 'font-mono text-foreground' : ''"
                        >
                          {{
                            match.type === "keyword"
                              ? match.value
                              : t("plugins.market.match." + match.type)
                          }}
                        </span>
                      </div>
                      <Button
                        v-if="command.role === 'text-search'"
                        variant="outline"
                        size="sm"
                        class="h-7 text-xs"
                        :disabled="busy || !plugin.enabled || !enabled(command)"
                        :aria-pressed="preferred === command.id"
                        @click="changeCommand(command, true)"
                      >
                        {{
                          t(
                            preferred === command.id
                              ? "plugins.removePreferred"
                              : "plugins.makePreferred",
                          )
                        }}
                      </Button>
                    </div>
                  </div>
                </div>
                <Button variant="outline" size="sm" @click="host.commandsRun('sol:quick-center')"
                  ><Keyboard class="size-3.5" />{{ t("plugins.commandShortcuts") }}</Button
                >
              </section>
            </TabsContent>
            <TabsContent
              value="settings"
              force-mount
              class="space-y-6 data-[state=inactive]:hidden"
            >
              <PluginSettingsPanel
                v-if="settingsEditorId === plugin.id"
                :plugin="plugin"
                :disabled="busy"
                @saved="refresh().catch((cause) => (error = asHostError(cause).message))"
              />
            </TabsContent>
            <TabsContent
              value="permissions"
              force-mount
              class="space-y-5 data-[state=inactive]:hidden"
            >
              <div class="space-y-1 border-b border-border pb-3">
                <h3 class="text-sm font-semibold">{{ t("plugins.detail.permissions") }}</h3>
                <p class="text-xs leading-5 text-muted-foreground">
                  {{ t("plugins.detail.permissionsHint") }}
                </p>
              </div>
              <ul v-if="plugin.permissions.length" class="text-sm">
                <li v-for="permission in plugin.permissions" :key="permission" class="py-3">
                  {{ permission }}
                </li>
              </ul>
              <p v-else class="text-sm text-muted-foreground">
                {{ t("plugins.detail.noPermissions") }}
              </p>
              <div v-if="plugin.http" class="mt-3 space-y-2">
                <PluginHttpScopes :scopes="plugin.http.scopes" />
                <p class="text-xs text-muted-foreground">
                  {{ t(plugin.http.authorized ? "plugins.httpAuthorized" : "plugins.httpPending") }}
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
            </TabsContent>
          </Tabs>
          <div v-if="plugin.uninstallPending" class="mt-3 space-y-2">
            <p role="alert" class="text-sm text-destructive">{{ plugin.uninstallPending.error }}</p>
            <Button variant="outline" size="sm" :disabled="busy" @click="retryUninstall(plugin)">{{
              t("plugins.retryUninstall")
            }}</Button>
          </div>
        </article>
      </template>
    </PluginMarket>
  </section>
</template>

<style scoped>
:deep([data-slot="switch"]) {
  border-color: var(--input);
}
</style>
