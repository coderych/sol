<script setup lang="ts">
import { PhCamera } from "@phosphor-icons/vue";
import { computed } from "vue";
import { t } from "../../lib/i18n";
import { DEFAULT_ICON_SVG } from "../../lib/meta";

const props = withDefaults(
  defineProps<{
    src?: string;
    size?: "sm" | "md" | "lg";
    disabled?: boolean;
  }>(),
  { src: "", size: "sm", disabled: false },
);

const emit = defineEmits<{ pick: [] }>();

const hasImage = computed(() => Boolean(props.src));
</script>

<template>
  <button
    type="button"
    class="group relative shrink-0 overflow-hidden border border-border bg-muted/40 text-muted-foreground transition-[border-color,box-shadow] hover:border-ring/60 focus-visible:ring-2 focus-visible:ring-ring/40 focus-visible:outline-none disabled:pointer-events-none disabled:opacity-50"
    :class="
      size === 'lg'
        ? 'size-12 rounded-[14px]'
        : size === 'md'
          ? 'size-10 rounded-xl'
          : 'size-8 rounded-lg'
    "
    :disabled="disabled"
    :aria-label="t('form.iconChange')"
    :title="t('form.iconChange')"
    @click="emit('pick')"
  >
    <img v-if="hasImage" :src="src" alt="" class="size-full object-cover" />
    <span
      v-else
      class="flex size-full items-center justify-center [&_svg]:size-full"
      v-html="DEFAULT_ICON_SVG"
    />
    <span
      class="absolute inset-0 flex items-center justify-center bg-black/45 text-white opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100"
    >
      <PhCamera
        :class="size === 'lg' ? 'size-4' : size === 'md' ? 'size-3.5' : 'size-3'"
        weight="fill"
      />
    </span>
  </button>
</template>
