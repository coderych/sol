<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { FolderPlus, Trash2 } from "@lucide/vue";
import type {
  InstalledPluginInfo,
  JsonValue,
  PluginCommandInfo,
  PluginSettingsDetails,
} from "@sol/core";
import { Button, Input, Switch } from "@sol/ui";
import EntityIcon from "@/components/EntityIcon.vue";
import { useI18n } from "@/composables/use-i18n";
import { useSettings } from "@/composables/use-settings";
import { asHostError, host, listenHost } from "@/lib/host";
import type { UnlistenFn } from "@tauri-apps/api/event";

const { t } = useI18n();
const store = useSettings();
const plugins = shallowRef<InstalledPluginInfo[]>([]);
const drafts = ref<Record<string, Record<string, unknown>>>({});
const secretState = ref<Record<string, boolean>>({});
const secretInputs = ref<Record<string, string>>({});
const busy = ref<string | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);
const notice = ref<string | null>(null);
const unlisteners: UnlistenFn[] = [];

const preferred = computed(() => store.snapshot.value?.value.preferredTextSearchCommandId ?? null);
const textSearchCommands = computed(() =>
  plugins.value.flatMap((plugin) =>
    plugin.commands
      .filter((command) => command.role === "text-search")
      .map((command) => ({ plugin, command })),
  ),
);
const preferredMissing = computed(
  () =>
    preferred.value !== null &&
    !textSearchCommands.value.some((entry) => entry.command.id === preferred.value),
);

function draftFor(plugin: InstalledPluginInfo): Record<string, unknown> {
  drafts.value[plugin.id] ??= { ...plugin.settings.values };
  return drafts.value[plugin.id]!;
}

function secretKey(pluginId: string, field: string): string {
  return `${pluginId}\u0000${field}`;
}

function fieldValue(plugin: InstalledPluginInfo, key: string): unknown {
  return draftFor(plugin)[key];
}

function setField(plugin: InstalledPluginInfo, key: string, value: unknown): void {
  drafts.value[plugin.id] = { ...draftFor(plugin), [key]: value };
}

function applyPlugin(plugin: InstalledPluginInfo): void {
  plugins.value = plugins.value.map((entry) => (entry.id === plugin.id ? plugin : entry));
  drafts.value[plugin.id] = { ...plugin.settings.values };
}

async function load(): Promise<void> {
  loading.value = true;
  try {
    plugins.value = await host.pluginsList();
    for (const plugin of plugins.value) {
      draftFor(plugin);
      await loadSecrets(plugin);
    }
    error.value = null;
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    loading.value = false;
  }
}

async function loadSecrets(plugin: InstalledPluginInfo): Promise<void> {
  for (const field of plugin.settings.fields.filter((entry) => entry.secret)) {
    try {
      secretState.value[secretKey(plugin.id, field.key)] = await host.pluginsSecret(
        plugin.id,
        field.key,
      );
    } catch {
      secretState.value[secretKey(plugin.id, field.key)] = false;
    }
  }
}

async function installLocal(): Promise<void> {
  error.value = null;
  notice.value = null;
  try {
    const path = await host.pickDirectory(t("plugins.pickDirectory"));
    if (!path) {
      return;
    }
    busy.value = "install";
    const plugin = await host.pluginsInstall(path);
    await load();
    notice.value = t("plugins.installed", { name: plugin.name });
  } catch (cause) {
    error.value = asHostError(cause).detail ?? asHostError(cause).message;
  } finally {
    busy.value = null;
  }
}

async function setEnabled(plugin: InstalledPluginInfo, enabled: boolean): Promise<void> {
  busy.value = plugin.id;
  error.value = null;
  try {
    await host.pluginsSetEnabled(plugin.id, enabled);
    await load();
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = null;
  }
}

async function uninstall(plugin: InstalledPluginInfo): Promise<void> {
  if (!window.confirm(t("plugins.uninstallConfirm", { name: plugin.name }))) {
    return;
  }
  const removeData = window.confirm(t("plugins.removeDataConfirm"));
  busy.value = plugin.id;
  try {
    await host.pluginsUninstall(plugin.id, removeData);
    await load();
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = null;
  }
}

async function saveSettings(plugin: InstalledPluginInfo): Promise<void> {
  busy.value = `${plugin.id}:settings`;
  error.value = null;
  notice.value = null;
  try {
    const detail = await host.pluginsSettingsSave(
      plugin.id,
      draftFor(plugin),
      plugin.settings.revision,
    );
    applyPlugin({ ...plugin, settings: detail });
    notice.value = t("plugins.settingsSaved");
  } catch (cause) {
    error.value = asHostError(cause).detail ?? asHostError(cause).message;
  } finally {
    busy.value = null;
  }
}

async function resetSettings(plugin: InstalledPluginInfo): Promise<void> {
  if (!window.confirm(t("plugins.resetConfirm"))) {
    return;
  }
  busy.value = `${plugin.id}:settings`;
  try {
    const detail = await host.pluginsSettingsReset(plugin.id, plugin.settings.revision);
    applyPlugin({ ...plugin, settings: detail });
    notice.value = t("plugins.settingsReset");
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    busy.value = null;
  }
}

async function saveSecret(plugin: InstalledPluginInfo, field: string): Promise<void> {
  const key = secretKey(plugin.id, field);
  const value = secretInputs.value[key] ?? "";
  if (!value) {
    return;
  }
  try {
    await host.pluginsSetSecret(plugin.id, field, value);
    secretInputs.value[key] = "";
    secretState.value[key] = true;
    notice.value = t("plugins.secretSaved");
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}

async function removeSecret(plugin: InstalledPluginInfo, field: string): Promise<void> {
  const key = secretKey(plugin.id, field);
  try {
    await host.pluginsRemoveSecret(plugin.id, field);
    secretState.value[key] = false;
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}

async function toggleCommand(command: PluginCommandInfo, enabled: boolean): Promise<void> {
  try {
    await host.pluginsSetCommandEnabled(command.id, enabled);
    await load();
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}

async function setPreferred(commandId: string): Promise<void> {
  try {
    await host.pluginsSetPreferredTextSearch(commandId || null);
    await store.load();
  } catch (cause) {
    error.value = asHostError(cause).message;
  }
}

function optionLabel(value: JsonValue): string {
  return typeof value === "string" ? value : JSON.stringify(value);
}

function asText(value: unknown): string {
  return typeof value === "string" ? value : value == null ? "" : String(value);
}

function fieldInputValue(plugin: InstalledPluginInfo, key: string): string {
  const value = fieldValue(plugin, key);
  return typeof value === "number" ? String(value) : asText(value);
}

function asNumber(input: unknown, fallback: number): number {
  const parsed = Number(input);
  return Number.isFinite(parsed) ? parsed : fallback;
}

function jsonFieldValue(plugin: InstalledPluginInfo, key: string): string {
  return JSON.stringify(fieldValue(plugin, key) ?? null, null, 2);
}

function setJsonField(plugin: InstalledPluginInfo, key: string, raw: string): void {
  try {
    setField(plugin, key, JSON.parse(raw) as unknown);
    error.value = null;
  } catch {
    error.value = t("plugins.invalidJson");
  }
}

function revisionOf(detail: PluginSettingsDetails): string {
  return t("plugins.revision", { revision: detail.revision });
}

onMounted(async () => {
  await load();
  unlisteners.push(await listenHost("plugins:changed", () => void load()));
});

onBeforeUnmount(() => {
  for (const unlisten of unlisteners) {
    unlisten();
  }
});
</script>

<template>
  <section class="space-y-4">
    <div class="flex items-center justify-between gap-3">
      <div>
        <h2 class="text-sm font-medium">{{ t("plugins.title") }}</h2>
        <p class="mt-0.5 text-xs text-muted-foreground">{{ t("plugins.description") }}</p>
      </div>
      <Button variant="outline" size="sm" :disabled="busy === 'install'" @click="installLocal">
        <FolderPlus class="mr-1.5 size-3.5" aria-hidden="true" />
        {{ t("plugins.installLocal") }}
      </Button>
    </div>

    <p v-if="error" class="rounded-lg border border-border px-3 py-2 text-xs text-destructive">
      {{ error }}
    </p>
    <p v-if="notice" class="rounded-lg border border-border px-3 py-2 text-xs text-foreground">
      {{ notice }}
    </p>

    <div v-if="textSearchCommands.length > 0" class="rounded-lg border border-border p-3">
      <label class="block text-xs font-medium">{{ t("plugins.preferredTextSearch") }}</label>
      <select
        class="mt-2 w-full rounded-md border-[0.5px] border-border bg-background px-2 py-1.5 text-sm outline-none"
        :value="preferred ?? ''"
        @change="setPreferred(($event.target as HTMLSelectElement).value)"
      >
        <option value="">{{ t("plugins.preferredNone") }}</option>
        <option
          v-for="entry in textSearchCommands"
          :key="entry.command.id"
          :value="entry.command.id"
        >
          {{ entry.plugin.name }} · {{ entry.command.name }}
        </option>
      </select>
      <p class="mt-1 text-[11px] text-muted-foreground">{{ t("plugins.preferredHint") }}</p>
      <p v-if="preferredMissing" class="mt-1 text-[11px] text-destructive">
        {{ t("plugins.preferredMissing") }}
      </p>
    </div>

    <p v-if="loading && plugins.length === 0" class="text-sm text-muted-foreground">
      {{ t("search.loading") }}
    </p>
    <div
      v-else-if="plugins.length === 0"
      class="rounded-lg border border-border px-3 py-6 text-center"
    >
      <p class="text-sm">{{ t("plugins.empty.title") }}</p>
      <p class="mt-1 text-xs text-muted-foreground">{{ t("plugins.empty.hint") }}</p>
    </div>

    <article
      v-for="plugin in plugins"
      :key="plugin.id"
      class="space-y-3 rounded-lg border border-border p-3"
    >
      <div class="flex items-start gap-3">
        <EntityIcon
          kind="plugin"
          :src="plugin.iconUrl ?? undefined"
          :size="32"
          :alt="plugin.name"
        />
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-2">
            <h3 class="text-sm font-medium">{{ plugin.name }}</h3>
            <span class="text-[11px] text-muted-foreground">v{{ plugin.version }}</span>
            <span
              v-if="!plugin.enabled"
              class="rounded border-[0.5px] border-border px-1.5 py-0.5 text-[10px] text-muted-foreground"
            >
              {{ t("plugins.disabled") }}
            </span>
          </div>
          <p v-if="plugin.description" class="mt-0.5 text-xs text-muted-foreground">
            {{ plugin.description }}
          </p>
          <p class="mt-1 text-[11px] text-muted-foreground">
            {{ plugin.id }}
          </p>
          <div class="mt-2 flex flex-wrap gap-1">
            <span
              v-for="permission in plugin.permissions"
              :key="permission"
              class="rounded border-[0.5px] border-border px-1.5 py-0.5 text-[10px] text-muted-foreground"
            >
              {{ permission }}
            </span>
            <span v-if="plugin.permissions.length === 0" class="text-[10px] text-muted-foreground">
              {{ t("plugins.noPermissions") }}
            </span>
          </div>
        </div>
        <div class="flex shrink-0 items-center gap-2">
          <Switch
            :model-value="plugin.enabled"
            :aria-label="t('plugins.enabled')"
            :disabled="busy === plugin.id"
            @update:model-value="setEnabled(plugin, $event)"
          />
          <Button
            variant="ghost"
            size="sm"
            :disabled="busy === plugin.id"
            @click="uninstall(plugin)"
          >
            <Trash2 class="size-3.5" aria-hidden="true" />
          </Button>
        </div>
      </div>

      <ul v-if="plugin.diagnostics.length > 0" class="space-y-1">
        <li
          v-for="(item, index) in plugin.diagnostics"
          :key="index"
          class="text-[11px] text-destructive"
        >
          {{ item }}
        </li>
      </ul>

      <div v-if="plugin.commands.length > 0" class="space-y-1.5">
        <p class="text-xs font-medium">{{ t("plugins.commands") }}</p>
        <div
          v-for="command in plugin.commands"
          :key="command.id"
          class="flex items-center justify-between gap-3 rounded-md border-[0.5px] border-border px-2 py-1.5"
        >
          <span class="min-w-0 flex-1 truncate text-xs">
            {{ command.name }}
            <span class="ml-1 text-[10px] text-muted-foreground">{{ command.id }}</span>
          </span>
          <Switch
            :model-value="command.enabled"
            :aria-label="command.name"
            @update:model-value="toggleCommand(command, $event)"
          />
        </div>
      </div>

      <div class="space-y-2">
        <div class="flex items-center justify-between">
          <p class="text-xs font-medium">{{ t("plugins.settings") }}</p>
          <span class="text-[10px] text-muted-foreground">{{ revisionOf(plugin.settings) }}</span>
        </div>
        <div
          v-for="field in plugin.settings.fields"
          :key="field.key"
          class="flex flex-wrap items-center gap-2"
        >
          <label class="w-36 shrink-0 text-xs text-muted-foreground">{{ field.title }}</label>
          <template v-if="field.secret">
            <Input
              :model-value="secretInputs[secretKey(plugin.id, field.key)] ?? ''"
              type="password"
              class="h-8 max-w-56 flex-1 text-xs"
              :placeholder="
                secretState[secretKey(plugin.id, field.key)]
                  ? t('plugins.secretSet')
                  : t('plugins.secretEmpty')
              "
              @update:model-value="secretInputs[secretKey(plugin.id, field.key)] = String($event)"
            />
            <Button size="sm" variant="outline" @click="saveSecret(plugin, field.key)">
              {{ t("plugins.saveSecret") }}
            </Button>
            <Button
              v-if="secretState[secretKey(plugin.id, field.key)]"
              size="sm"
              variant="ghost"
              @click="removeSecret(plugin, field.key)"
            >
              {{ t("plugins.removeSecret") }}
            </Button>
          </template>
          <template v-else-if="field.kind === 'boolean'">
            <Switch
              :model-value="Boolean(fieldValue(plugin, field.key))"
              :aria-label="field.title"
              @update:model-value="setField(plugin, field.key, $event)"
            />
          </template>
          <template v-else-if="field.options.length > 0">
            <select
              class="h-8 min-w-40 rounded-md border-[0.5px] border-border bg-background px-2 text-xs outline-none"
              :value="asText(fieldValue(plugin, field.key))"
              @change="setField(plugin, field.key, ($event.target as HTMLSelectElement).value)"
            >
              <option
                v-for="option in field.options"
                :key="optionLabel(option)"
                :value="optionLabel(option)"
              >
                {{ optionLabel(option) }}
              </option>
            </select>
          </template>
          <template v-else-if="field.kind === 'integer' || field.kind === 'number'">
            <Input
              type="number"
              class="h-8 max-w-40 flex-1 text-xs"
              :min="field.minimum ?? undefined"
              :max="field.maximum ?? undefined"
              :model-value="fieldInputValue(plugin, field.key)"
              @update:model-value="
                setField(
                  plugin,
                  field.key,
                  asNumber($event, Number(fieldValue(plugin, field.key) ?? 0)),
                )
              "
            />
          </template>
          <template v-else-if="field.kind === 'object' || field.kind === 'array'">
            <textarea
              class="min-h-20 max-w-96 flex-1 rounded-md border-[0.5px] border-border bg-background px-2 py-1 font-mono text-[11px] outline-none"
              spellcheck="false"
              :value="jsonFieldValue(plugin, field.key)"
              @change="
                setJsonField(plugin, field.key, ($event.target as HTMLTextAreaElement).value)
              "
            />
          </template>
          <template v-else>
            <Input
              class="h-8 max-w-56 flex-1 text-xs"
              :model-value="asText(fieldValue(plugin, field.key))"
              @update:model-value="setField(plugin, field.key, String($event))"
            />
          </template>
        </div>
        <p v-if="plugin.settings.fields.length === 0" class="text-[11px] text-muted-foreground">
          {{ t("plugins.noSettings") }}
        </p>
        <div class="flex gap-2 pt-1">
          <Button
            size="sm"
            :disabled="busy === `${plugin.id}:settings`"
            @click="saveSettings(plugin)"
          >
            {{ t("plugins.saveSettings") }}
          </Button>
          <Button size="sm" variant="outline" @click="resetSettings(plugin)">
            {{ t("settings.reset") }}
          </Button>
        </div>
      </div>
    </article>
  </section>
</template>
