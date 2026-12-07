<script setup lang="ts">
import {
  PhArrowClockwise,
  PhArrowSquareOut,
  PhCheck,
  PhCheckCircle,
  PhCopy,
  PhPackage,
  PhPlay,
  PhStop,
  PhWarningCircle,
} from "@phosphor-icons/vue";
import type { PathItem, PluginProjectInfo, PluginProjectPatch } from "@sol/sdk";
import {
  Button,
  Input,
  Label,
  ScrollArea,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
} from "@sol/ui";
import { computed, ref, watch } from "vue";
import { t } from "../../lib/i18n";
import { FRAMEWORKS } from "../../lib/meta";
import {
  PACKAGE_MANAGERS,
  installCommand,
  type PackageManager,
  packageManager,
  runCommand,
} from "../../lib/package-managers";
import type { ProjectRecord } from "../../lib/projects";
import IconPicker from "./IconPicker.vue";

const props = defineProps<{
  record: ProjectRecord;
  busy: boolean;
  copyCommand: (text: string) => Promise<void>;
  pickFile: () => Promise<PathItem | null>;
}>();

const emit = defineEmits<{
  save: [patch: PluginProjectPatch];
  startPreview: [origin: string | null];
  stopPreview: [];
  reloadPreview: [];
  openPreview: [];
  validate: [];
  package: [];
  reveal: [];
  updateDevUrl: [value: string];
}>();

const info = computed<PluginProjectInfo | null>(() => props.record.info);
const previewing = computed(() => Boolean(info.value?.development));
const iconUrl = computed(() => info.value?.iconUrl || props.record.iconUrl || "");

const tab = ref("info");
const name = ref("");
const id = ref("");
const description = ref("");
const version = ref("");
const iconFile = ref<PathItem | null>(null);
const devUrl = ref("");

// 记录对象是就地更新的，info 变化同样需要回填表单。
watch(
  () => [props.record.root, props.record.info] as const,
  () => {
    const record = props.record;
    name.value = record.info?.name ?? record.name;
    id.value = record.info?.id ?? record.id;
    description.value = record.info?.description ?? "";
    version.value = record.info?.version ?? "0.1.0";
    iconFile.value = null;
    devUrl.value = record.devUrl;
  },
  { immediate: true },
);

const kindLabel = computed(() => {
  const kind = info.value?.kind;
  if (kind === "script") return t("form.kind.script");
  if (kind === "mixed") return t("form.kind.mixed");
  if (kind === "ui") return t("form.kind.ui");
  return "—";
});
const frameworkLabel = computed(() => {
  const framework = info.value?.framework;
  return FRAMEWORKS.find((option) => option.id === framework)?.label ?? "—";
});
const languageLabel = computed(() => {
  if (!info.value) return "—";
  return info.value.language === "js" ? "JavaScript" : "TypeScript";
});
const meta = computed(() =>
  [kindLabel.value, frameworkLabel.value, languageLabel.value].join(" · "),
);

/** 包管理器选择在插件内共享，切换工程后保持。 */
const manager = computed({
  get: () => packageManager.value as string,
  set: (value: string) => {
    packageManager.value = value as PackageManager;
  },
});

const installCmd = computed(() => installCommand(packageManager.value));
const devCmd = computed(() => runCommand(packageManager.value, "dev"));
const buildCmd = computed(() => runCommand(packageManager.value, "build"));

const commandRows = computed(() => [
  { key: "install", label: t("detail.guide.install"), command: installCmd.value },
  { key: "dev", label: t("detail.guide.dev"), command: devCmd.value },
  { key: "build", label: t("detail.guide.build"), command: buildCmd.value },
]);

const patch = computed<PluginProjectPatch>(() => {
  const result: PluginProjectPatch = {};
  const current = info.value;
  if (!current) return result;
  if (name.value.trim() && name.value.trim() !== current.name) result.name = name.value.trim();
  if (id.value.trim() && id.value.trim() !== current.id) result.id = id.value.trim();
  if (description.value.trim() !== (current.description ?? ""))
    result.description = description.value.trim();
  if (version.value.trim() && version.value.trim() !== current.version)
    result.version = version.value.trim();
  if (iconFile.value) result.iconToken = iconFile.value.pathToken;
  return result;
});
const dirty = computed(() => Object.keys(patch.value).length > 0);

function save(): void {
  if (!dirty.value) return;
  emit("save", patch.value);
}

async function chooseIcon(): Promise<void> {
  const selected = await props.pickFile();
  if (selected) iconFile.value = selected;
}

function updateDevUrl(): void {
  emit("updateDevUrl", devUrl.value.trim());
}

function startPreview(): void {
  const origin = devUrl.value.trim();
  emit("startPreview", origin || null);
}

async function copy(command: string): Promise<void> {
  await props.copyCommand(command);
}
</script>
<template>
  <div class="flex h-full min-h-0 flex-col">
    <header class="flex shrink-0 items-center gap-3 px-6 pt-5">
      <div class="relative shrink-0">
        <IconPicker size="md" :src="iconUrl" :disabled="busy" @pick="chooseIcon" />
        <span
          v-if="iconFile"
          class="absolute -right-1 -bottom-1 flex size-4 items-center justify-center rounded-full bg-emerald-600 text-white ring-2 ring-background"
          :title="iconFile.name"
        >
          <PhCheck class="size-2.5" weight="bold" />
        </span>
      </div>
      <div class="min-w-0 flex-1">
        <div class="flex min-w-0 items-center gap-2">
          <h2 class="truncate text-[15px] leading-5 font-semibold">
            {{ info?.name || record.name }}
          </h2>
          <span
            v-if="previewing"
            class="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold leading-3 text-amber-600 dark:text-amber-400"
            >DEV</span
          >
          <span
            v-if="info"
            class="shrink-0 rounded-md bg-muted px-1.5 py-0.5 font-mono text-[10px] leading-3 text-muted-foreground"
            >v{{ info.version }}</span
          >
        </div>
        <p class="mt-0.5 truncate text-[11px] leading-4 text-muted-foreground">
          <span class="font-mono">{{ info?.id || record.id || record.root }}</span>
          <template v-if="info"> · {{ meta }}</template>
        </p>
      </div>
      <div class="flex shrink-0 items-center gap-1.5">
        <Button variant="outline" size="xs" :disabled="busy" @click="emit('reveal')">
          <PhArrowSquareOut class="size-3" />{{ t("detail.reveal") }}
        </Button>
        <Button variant="outline" size="xs" :disabled="busy" @click="emit('package')">
          <PhPackage class="size-3" />{{ t("detail.package") }}
        </Button>
      </div>
    </header>

    <p
      v-if="record.error"
      role="alert"
      class="mx-6 mt-3 flex items-start gap-1.5 rounded-xl border border-destructive/30 bg-destructive/5 px-3 py-2 text-xs text-destructive"
    >
      <PhWarningCircle class="mt-px size-3.5 shrink-0" />
      <span>{{ record.error }}</span>
    </p>

    <Tabs v-model="tab" class="mt-2 flex min-h-0 flex-1 flex-col gap-0">
      <div class="shrink-0 px-6">
        <TabsList>
          <TabsTrigger value="info">{{ t("detail.info") }}</TabsTrigger>
          <TabsTrigger value="guide">{{ t("detail.guide") }}</TabsTrigger>
        </TabsList>
      </div>

      <TabsContent value="info" class="min-h-0 flex-1">
        <ScrollArea class="h-full">
          <div class="px-6 py-4">
            <div class="grid gap-4 sm:grid-cols-3">
              <div class="space-y-1.5">
                <Label for="detail-name">{{ t("form.name") }}</Label>
                <Input id="detail-name" v-model="name" :disabled="busy" maxlength="128" />
              </div>
              <div class="space-y-1.5">
                <Label for="detail-id">{{ t("form.id") }}</Label>
                <Input
                  id="detail-id"
                  v-model="id"
                  class="font-mono"
                  :disabled="busy || previewing"
                  maxlength="128"
                  spellcheck="false"
                />
              </div>
              <div class="space-y-1.5">
                <Label for="detail-version">{{ t("detail.version") }}</Label>
                <Input id="detail-version" v-model="version" class="font-mono" :disabled="busy" />
              </div>
            </div>

            <div class="mt-4 space-y-1.5">
              <Label for="detail-description">{{ t("form.description") }}</Label>
              <Textarea
                id="detail-description"
                v-model="description"
                rows="2"
                maxlength="500"
                :disabled="busy"
                :placeholder="t('form.descriptionPlaceholder')"
              />
            </div>

            <div class="mt-5 flex items-center gap-2">
              <Button size="sm" :disabled="busy || !dirty" @click="save">
                {{ busy ? t("detail.saving") : t("detail.save") }}
              </Button>
            </div>
          </div>
        </ScrollArea>
      </TabsContent>

      <TabsContent value="guide" class="min-h-0 flex-1">
        <ScrollArea class="h-full">
          <div class="space-y-6 px-6 py-4">
            <section class="space-y-2">
              <div class="flex items-center gap-2">
                <h3 class="text-[13px] font-medium">{{ t("detail.preview") }}</h3>
                <span
                  class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] leading-3"
                  :class="
                    previewing
                      ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-600 dark:text-emerald-400'
                      : 'border-border text-muted-foreground'
                  "
                >
                  <span
                    class="size-1.5 rounded-full"
                    :class="previewing ? 'bg-emerald-500' : 'bg-muted-foreground/50'"
                  />
                  {{ previewing ? t("detail.previewing") : t("detail.notPreviewing") }}
                </span>
              </div>
              <div class="flex flex-wrap items-center gap-2">
                <Input
                  id="detail-dev-url"
                  v-model="devUrl"
                  class="min-w-[200px] flex-1 font-mono"
                  :aria-label="t('detail.devUrl')"
                  :placeholder="t('detail.devUrlPlaceholder')"
                  :disabled="busy"
                  spellcheck="false"
                  @change="updateDevUrl"
                />
                <div class="flex flex-wrap items-center gap-2">
                  <Button v-if="!previewing" size="sm" :disabled="busy" @click="startPreview">
                    <PhPlay class="size-3.5" />{{ t("detail.startPreview") }}
                  </Button>
                  <template v-else>
                    <Button size="sm" :disabled="busy" @click="emit('openPreview')">
                      <PhArrowSquareOut class="size-3.5" />{{ t("detail.openPreview") }}
                    </Button>
                    <Button
                      variant="outline"
                      size="sm"
                      :disabled="busy"
                      @click="emit('reloadPreview')"
                    >
                      <PhArrowClockwise class="size-3.5" />{{ t("detail.reloadPreview") }}
                    </Button>
                    <Button
                      variant="outline"
                      size="sm"
                      :disabled="busy"
                      @click="emit('stopPreview')"
                    >
                      <PhStop class="size-3.5" />{{ t("detail.stopPreview") }}
                    </Button>
                  </template>
                  <Button variant="outline" size="sm" :disabled="busy" @click="emit('validate')">
                    <PhCheckCircle class="size-3.5" />{{ t("detail.validate") }}
                  </Button>
                </div>
              </div>
              <p
                v-if="info && !info.built && !devUrl.trim()"
                class="rounded-lg border border-amber-500/25 bg-amber-500/5 px-3 py-2 text-xs text-amber-700 dark:text-amber-400"
              >
                {{ t("detail.unbuiltHint") }}
              </p>
            </section>

            <section class="space-y-2">
              <div class="flex flex-wrap items-center gap-3">
                <h3 class="text-[13px] font-medium">{{ t("detail.guide.commands") }}</h3>
                <Tabs v-model="manager" class="gap-0">
                  <TabsList
                    class="h-auto w-auto gap-0.5 rounded-lg border-0 border-b-0 bg-muted/70 p-0.5"
                    :aria-label="t('detail.guide.packageManager')"
                  >
                    <TabsTrigger
                      v-for="option in PACKAGE_MANAGERS"
                      :key="option.id"
                      :value="option.id"
                      class="h-6 rounded-md border-0 border-b-0 px-2 text-[11px] font-medium text-muted-foreground data-[state=active]:bg-background data-[state=active]:text-foreground data-[state=active]:shadow-xs data-[state=active]:ring-1 data-[state=active]:ring-border"
                    >
                      {{ option.label }}
                    </TabsTrigger>
                  </TabsList>
                </Tabs>
              </div>
              <ul class="divide-y divide-border/70">
                <li v-for="row in commandRows" :key="row.key" class="flex items-center gap-3 py-2">
                  <span class="w-24 shrink-0 text-xs text-muted-foreground">{{ row.label }}</span>
                  <code class="min-w-0 flex-1 truncate font-mono text-[11px]">{{
                    row.command
                  }}</code>
                  <Button
                    variant="ghost"
                    size="icon-xs"
                    :aria-label="t('detail.copy')"
                    @click="copy(row.command)"
                  >
                    <PhCopy class="size-3.5" />
                  </Button>
                </li>
              </ul>
            </section>
          </div>
        </ScrollArea>
      </TabsContent>
    </Tabs>
  </div>
</template>
