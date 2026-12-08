<script setup lang="ts">
import { PhFileText as FileText, PhX as X } from "@phosphor-icons/vue";
import type { CapsuleItem } from "@sol/core";
import EntityIcon from "@/components/EntityIcon.vue";
import { useI18n } from "@/composables/use-i18n";

const props = defineProps<{ items: CapsuleItem[] }>();
const emit = defineEmits<{ remove: [index: number]; activate: [index: number] }>();
const { t } = useI18n();

function basename(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

function summary(item: CapsuleItem): string {
  if (item.kind === "text") {
    return item.text.replace(/\s+/g, " ").trim() || t("search.capsuleText");
  }
  if (item.kind === "image") {
    return `${t("search.capsuleImage")} ${item.width}×${item.height}`;
  }
  return basename(item.paths[0] ?? "");
}

function detail(item: CapsuleItem): string {
  if (item.kind === "text") {
    return item.text;
  }
  if (item.kind === "image") {
    return item.path;
  }
  return item.paths.join("\n");
}
</script>

<template>
  <div class="flex shrink-0 items-center gap-1.5" :aria-label="t('search.capsuleAria')">
    <div
      v-for="(item, index) in props.items"
      :key="item.kind + item.id"
      class="sol-chip flex h-9 max-w-[180px] shrink-0 items-center gap-1 overflow-hidden text-xs"
      :title="detail(item)"
    >
      <button
        type="button"
        class="flex h-full min-w-0 items-center gap-1.5"
        :class="item.kind === 'image' ? 'pl-1' : 'pl-2'"
        :aria-label="t('search.activateCapsule')"
        @click="emit('activate', index)"
      >
        <EntityIcon
          v-if="item.kind === 'image'"
          kind="image"
          class="rounded-[6px]"
          :path="item.path"
          :thumb-path="item.thumbPath"
          :size="28"
        />
        <EntityIcon
          v-else-if="item.kind === 'files'"
          kind="file"
          :path="item.paths[0]"
          :token="item.tokens[0]"
          :size="16"
        />
        <FileText
          v-else
          class="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
          aria-hidden="true"
        />
        <span class="truncate text-foreground/90">{{ summary(item) }}</span>
        <span
          v-if="item.kind === 'files' && item.paths.length > 1"
          class="shrink-0 text-xs text-muted-foreground"
        >
          {{ t("search.capsuleFiles", { count: item.paths.length }) }}
        </span>
      </button>
      <button
        type="button"
        class="sol-icon-button mr-0.5 size-5 shrink-0 rounded-full"
        :aria-label="t('search.removeItem')"
        @click="emit('remove', index)"
      >
        <X class="size-2.5" />
      </button>
    </div>
  </div>
</template>
