<script setup lang="ts">
import { PhCheck, PhWarningCircle } from "@phosphor-icons/vue";
import type {
  PathItem,
  PluginProjectFramework,
  PluginProjectKind,
  PluginProjectLanguage,
  PluginProjectOptions,
} from "@sol/sdk";
import { Button, Input, Label, ScrollArea, Tabs, TabsList, TabsTrigger, Textarea } from "@sol/ui";
import { computed, ref } from "vue";
import { t } from "../../lib/i18n";
import { FRAMEWORKS, KINDS, LANGUAGES } from "../../lib/meta";
import IconPicker from "./IconPicker.vue";

const props = defineProps<{
  busy: boolean;
  pickParent: () => Promise<PathItem | null>;
  pickFile: () => Promise<PathItem | null>;
}>();

const emit = defineEmits<{
  create: [project: PluginProjectOptions];
  cancel: [];
}>();

const iconFile = ref<PathItem | null>(null);
const name = ref("");
const id = ref("");
const description = ref("");
const kind = ref<PluginProjectKind>("ui");
const language = ref<PluginProjectLanguage>("ts");
const framework = ref<PluginProjectFramework>("vue");
const localError = ref("");

const idValid = computed(() => /^[a-z][a-z0-9-]*(\.[a-z][a-z0-9-]*)+$/.test(id.value.trim()));
const script = computed(() => kind.value === "script");

/** Tabs 组件只接受字符串，这里做一层显式收窄。 */
const kindModel = computed({
  get: () => kind.value as string,
  set: (value: string) => {
    kind.value = value as PluginProjectKind;
  },
});
const languageModel = computed({
  get: () => language.value as string,
  set: (value: string) => {
    language.value = value as PluginProjectLanguage;
  },
});
const frameworkModel = computed({
  get: () => framework.value as string,
  set: (value: string) => {
    framework.value = value as PluginProjectFramework;
  },
});
const kindHint = computed(() => {
  const option = KINDS.find((item) => item.id === kind.value);
  return t(option?.hintKey ?? "form.kind.uiHint");
});

async function chooseIcon(): Promise<void> {
  localError.value = "";
  const selected = await props.pickFile();
  if (selected) iconFile.value = selected;
}

async function submit(): Promise<void> {
  localError.value = "";
  if (!name.value.trim()) {
    localError.value = t("form.nameRequired");
    return;
  }
  if (!idValid.value) {
    localError.value = t("form.idInvalid");
    return;
  }
  const parent = await props.pickParent();
  if (!parent) return;
  emit("create", {
    parent: parent.displayPath,
    id: id.value.trim(),
    name: name.value.trim(),
    description: description.value.trim() || undefined,
    kind: kind.value,
    language: language.value,
    framework: script.value ? "base" : framework.value,
    iconToken: iconFile.value?.pathToken,
  });
}
</script>

<template>
  <div class="flex h-full min-h-0 flex-col">
    <ScrollArea class="min-h-0 flex-1">
      <div class="mx-auto flex max-w-2xl flex-col gap-5 px-6 py-5">
        <section class="flex items-center gap-3">
          <div class="relative shrink-0">
            <IconPicker size="lg" :disabled="busy" @pick="chooseIcon" />
            <span
              v-if="iconFile"
              class="absolute -right-1 -bottom-1 flex size-4 items-center justify-center rounded-full bg-emerald-600 text-white ring-2 ring-background"
            >
              <PhCheck class="size-2.5" weight="bold" />
            </span>
          </div>
          <div class="min-w-0 flex-1 space-y-1">
            <div class="flex min-w-0 items-center gap-2">
              <Label class="shrink-0">{{ t("form.icon") }}</Label>
              <span
                v-if="iconFile"
                class="min-w-0 truncate rounded bg-muted px-1.5 py-0.5 text-[11px] leading-3 text-foreground/80"
                :title="iconFile.name"
                >{{ iconFile.name }}</span
              >
            </div>
            <p class="text-xs leading-relaxed text-muted-foreground">{{ t("form.iconHint") }}</p>
          </div>
        </section>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="project-name">{{ t("form.name") }}</Label>
            <Input
              id="project-name"
              v-model="name"
              :placeholder="t('form.namePlaceholder')"
              :disabled="busy"
              maxlength="128"
            />
          </div>
          <div class="space-y-1.5">
            <Label for="project-id">{{ t("form.id") }}</Label>
            <Input
              id="project-id"
              v-model="id"
              class="font-mono"
              :placeholder="t('form.idPlaceholder')"
              :aria-invalid="Boolean(id) && !idValid"
              :disabled="busy"
              maxlength="128"
              spellcheck="false"
            />
            <p v-if="id && !idValid" class="text-xs text-destructive">{{ t("form.idHint") }}</p>
          </div>
        </div>

        <div class="space-y-1.5">
          <Label for="project-description">{{ t("form.description") }}</Label>
          <Textarea
            id="project-description"
            v-model="description"
            rows="2"
            maxlength="500"
            :disabled="busy"
            :placeholder="t('form.descriptionPlaceholder')"
          />
        </div>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-2">
            <Label>{{ t("form.type") }}</Label>
            <Tabs v-model="kindModel" class="gap-0">
              <TabsList
                class="flex h-9 w-full gap-0.5 rounded-lg border-0 border-b-0 bg-muted/70 p-0.5"
              >
                <TabsTrigger
                  v-for="option in KINDS"
                  :key="option.id"
                  :value="option.id"
                  class="h-full flex-1 rounded-md border-0 border-b-0 px-2 text-xs font-medium text-muted-foreground data-[state=active]:bg-background dark:data-[state=active]:bg-white/10 data-[state=active]:text-foreground data-[state=active]:shadow-xs data-[state=active]:ring-1 data-[state=active]:ring-border"
                  :disabled="busy"
                >
                  {{ t(option.labelKey) }}
                </TabsTrigger>
              </TabsList>
            </Tabs>
            <p class="text-[11px] leading-4 text-muted-foreground">{{ kindHint }}</p>
          </div>
          <div class="space-y-2">
            <Label>{{ t("form.language") }}</Label>
            <Tabs v-model="languageModel" class="gap-0">
              <TabsList
                class="flex h-9 w-full gap-0.5 rounded-lg border-0 border-b-0 bg-muted/70 p-0.5"
              >
                <TabsTrigger
                  v-for="option in LANGUAGES"
                  :key="option.id"
                  :value="option.id"
                  class="h-full flex-1 gap-1.5 rounded-md border-0 border-b-0 px-2 text-xs font-medium text-muted-foreground data-[state=active]:bg-background dark:data-[state=active]:bg-white/10 data-[state=active]:text-foreground data-[state=active]:shadow-xs data-[state=active]:ring-1 data-[state=active]:ring-border"
                  :disabled="busy"
                >
                  <span
                    class="size-4 shrink-0 [&_svg]:size-full"
                    aria-hidden="true"
                    v-html="option.logo"
                  />
                  {{ option.label }}
                </TabsTrigger>
              </TabsList>
            </Tabs>
          </div>
        </div>

        <div class="space-y-2">
          <Label>{{ t("form.template") }}</Label>
          <Tabs v-model="frameworkModel" class="gap-0">
            <div :class="script ? 'pointer-events-none opacity-45' : ''">
              <TabsList
                class="flex h-9 w-full gap-0.5 rounded-lg border-0 border-b-0 bg-muted/70 p-0.5"
              >
                <TabsTrigger
                  v-for="option in FRAMEWORKS"
                  :key="option.id"
                  :value="option.id"
                  class="h-full flex-1 gap-2 rounded-md border-0 border-b-0 px-2 text-xs font-medium text-muted-foreground data-[state=active]:bg-background dark:data-[state=active]:bg-white/10 data-[state=active]:text-foreground data-[state=active]:shadow-xs data-[state=active]:ring-1 data-[state=active]:ring-border"
                  :disabled="busy || script"
                >
                  <span
                    class="size-4 shrink-0 [&_svg]:size-full"
                    aria-hidden="true"
                    v-html="option.logo"
                  />
                  {{ option.label }}
                </TabsTrigger>
              </TabsList>
            </div>
          </Tabs>
          <p v-if="script" class="text-[11px] leading-4 text-muted-foreground">
            {{ t("form.templateHint") }}
          </p>
        </div>
      </div>
    </ScrollArea>
    <div class="shrink-0 border-t border-border bg-background">
      <p
        v-if="localError"
        role="alert"
        class="mx-auto flex max-w-2xl items-start gap-1.5 px-6 pt-3 text-xs text-destructive"
      >
        <PhWarningCircle class="mt-px size-3.5 shrink-0" />
        <span>{{ localError }}</span>
      </p>
      <footer class="mx-auto flex max-w-2xl items-center gap-2 px-6 py-3">
        <Button size="sm" :disabled="busy" @click="submit">
          {{ busy ? t("form.creating") : t("form.create") }}
        </Button>
        <Button variant="ghost" size="sm" :disabled="busy" @click="emit('cancel')">
          {{ t("form.cancel") }}
        </Button>
      </footer>
    </div>
  </div>
</template>
