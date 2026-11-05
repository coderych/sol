<script setup lang="ts">
import { useTheme } from "@/composables/use-theme";
import { AppWindow, FileText, Image as ImageIcon } from "@lucide/vue";
import { computed, ref, watch } from "vue";
import { commandIcon } from "@/lib/command-icons";
import { assetUrl, host } from "@/lib/host";
import { imageIconColors, type IconColors } from "@/lib/icon-colors";

const props = withDefaults(
  defineProps<{
    kind: "app" | "file" | "image" | "image-file" | "host" | "command" | "asset";
    appId?: string;
    commandId?: string;
    path?: string;
    token?: string;
    thumbPath?: string | null;
    src?: string | null;
    size?: number;
    alt?: string;
  }>(),
  { size: 24, alt: "" },
);

const { dark } = useTheme();
const icon = computed(() => (props.kind === "command" ? commandIcon(props.commandId) : null));
const thumbnail = computed(() => props.kind === "image" || props.kind === "image-file");
const fallback = computed(() =>
  thumbnail.value ? ImageIcon : props.kind === "file" ? FileText : AppWindow,
);
const resolved = ref<string | null>(null);
const failed = ref(false);
const colors = ref<IconColors | null>(null);
const imageStyle = computed(() => {
  const bounds = colors.value?.bounds;
  return bounds
    ? {
        width: `${100 / bounds.width}%`,
        height: `${100 / bounds.height}%`,
        left: `${(-100 * bounds.left) / bounds.width}%`,
        top: `${(-100 * bounds.top) / bounds.height}%`,
      }
    : undefined;
});
let requestToken = 0;

function adaptBackground(event: Event): void {
  const image = event.target as HTMLImageElement;
  if (!thumbnail.value && image.getAttribute("src") === resolved.value) {
    colors.value = imageIconColors(image);
  }
}

async function fail(): Promise<void> {
  resolved.value = null;
  failed.value = true;
  colors.value = null;
}

async function resolve(): Promise<void> {
  const token = ++requestToken;
  failed.value = false;
  resolved.value = null;
  // 统一请求 96px：列表/聚合/胶囊共享同一份缓存，避免同图标多尺寸重复。
  const requestSize = 96;

  try {
    if (props.kind === "command" && !props.commandId?.startsWith("sol:system:")) {
      return;
    }
    if (props.kind === "host") {
      resolved.value = "/app-icon.png";
      return;
    }
    if (props.kind === "asset") {
      resolved.value = props.src ?? null;
      failed.value = !props.src;
      return;
    }
    if (props.kind === "image") {
      resolved.value = assetUrl(props.thumbPath ?? props.path);
      return;
    }
    let cached: string | null = null;
    if (props.kind === "command") {
      cached = await host.systemSettingsIcon(requestSize, dark.value);
    } else if (props.kind === "app" && props.appId) {
      cached = await host.appsIcon(props.appId, requestSize, dark.value);
    } else if (props.kind === "image-file" && props.token) {
      cached = await host.imagePreview(props.token, requestSize);
    } else if (props.kind === "file" && props.token) {
      cached = await host.fileIcon(props.token, requestSize);
    } else if (props.kind === "file" && props.path) {
      cached = await host.filesIcon(props.path, requestSize);
    }
    if (token !== requestToken) {
      return;
    }
    resolved.value = assetUrl(cached);
  } catch {
    if (token === requestToken) {
      await fail();
    }
  }
}

watch(resolved, () => {
  colors.value = null;
});

watch(
  () => [
    props.kind,
    props.appId,
    props.commandId,
    props.path,
    props.token,
    props.thumbPath,
    props.src,
    props.size,
    dark.value,
  ],
  () => {
    void resolve();
  },
  { immediate: true },
);
</script>

<template>
  <span
    class="sol-entity-icon inline-flex shrink-0 items-center justify-center overflow-hidden"
    :class="{ 'sol-entity-icon--tile': !thumbnail, 'sol-entity-icon--square': colors?.bounds }"
    :style="{
      width: `${size}px`,
      height: `${size}px`,
      '--icon-size': `${size}px`,
      '--icon-background': colors?.background,
    }"
  >
    <component
      :is="icon.component"
      v-if="icon && !resolved"
      :size="size * 0.6"
      :color="icon.color"
      :stroke-width="1.8"
      :role="alt ? 'img' : undefined"
      :aria-label="alt || undefined"
      :aria-hidden="alt ? undefined : true"
    />
    <img
      v-else-if="resolved && !failed"
      :src="resolved"
      :alt="alt"
      :crossorigin="thumbnail ? undefined : 'anonymous'"
      :style="imageStyle"
      class="sol-entity-icon__image object-contain"
      draggable="false"
      @load="adaptBackground"
      @error="fail"
    />
    <component
      :is="fallback"
      v-else
      :size="size * 0.6"
      :stroke-width="1.7"
      class="sol-entity-icon__fallback text-muted-foreground"
      :role="alt ? 'img' : undefined"
      :aria-label="alt || undefined"
      :aria-hidden="alt ? undefined : true"
    />
  </span>
</template>

<style scoped>
.sol-entity-icon {
  position: relative;
}

.sol-entity-icon__image {
  width: 100%;
  height: 100%;
}

.sol-entity-icon--tile {
  border-radius: 23%;
  background: var(--icon-background, #f2f2f2);
  box-shadow:
    0 calc(var(--icon-size) * 0.025) calc(var(--icon-size) * 0.045) #0f172a1a,
    0 calc(var(--icon-size) * 0.06) calc(var(--icon-size) * 0.12) #0f172a12;
}

.sol-entity-icon--tile::after {
  position: absolute;
  inset: 0;
  border: 1px solid #0f172a0d;
  border-radius: inherit;
  pointer-events: none;
  content: "";
}

.sol-entity-icon--tile .sol-entity-icon__image {
  width: 78%;
  height: 78%;
}

.sol-entity-icon--square .sol-entity-icon__image {
  position: absolute;
}

.sol-entity-icon--tile .sol-entity-icon__fallback {
  color: #64748b;
}

:global(.dark) .sol-entity-icon--tile {
  box-shadow:
    0 calc(var(--icon-size) * 0.025) calc(var(--icon-size) * 0.045) #00000040,
    0 calc(var(--icon-size) * 0.06) calc(var(--icon-size) * 0.12) #00000026;
}
</style>
