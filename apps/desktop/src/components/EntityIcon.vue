<script lang="ts">
const MAX_ICON_CACHE = 512;
const iconUrlCache = new Map<string, Promise<string | null>>();

function cachedIconFetch(
  key: string,
  loader: () => Promise<string | null>,
): Promise<string | null> {
  const hit = iconUrlCache.get(key);
  if (hit) {
    iconUrlCache.delete(key);
    iconUrlCache.set(key, hit);
    return hit;
  }
  const promise = loader()
    .then((result) => {
      if (!result) iconUrlCache.delete(key);
      return result;
    })
    .catch((error) => {
      iconUrlCache.delete(key);
      throw error;
    });
  if (iconUrlCache.size >= MAX_ICON_CACHE) {
    const oldest = iconUrlCache.keys().next().value;
    if (oldest !== undefined) iconUrlCache.delete(oldest);
  }
  iconUrlCache.set(key, promise);
  return promise;
}
</script>

<script setup lang="ts">
import { useTheme } from "@/composables/use-theme";
import {
  PhAppWindow as AppWindow,
  PhCommand as Command,
  PhFileText as FileText,
  PhImage as ImageIcon,
} from "@phosphor-icons/vue";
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
    dev?: boolean;
  }>(),
  { size: 24, alt: "" },
);

const { dark } = useTheme();
function isPluginAsset(src: string | null | undefined): boolean {
  return Boolean(
    src?.startsWith("http://sol-plugin.localhost/") || src?.startsWith("sol-plugin://"),
  );
}
const systemSetting = computed(
  () => props.kind === "command" && props.commandId?.startsWith("sol:system:"),
);
const pluginAsset = computed(() => {
  if (props.kind === "command") return !systemSetting.value && props.commandId !== "sol:about";
  if (!props.src) return false;
  if (props.kind === "asset") return props.src.startsWith("data:") || isPluginAsset(props.src);
  return false;
});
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
  const expectedSrc = resolved.value;
  if (!thumbnail.value && !pluginAsset.value && image.getAttribute("src") === expectedSrc) {
    const run = () => {
      if (resolved.value === expectedSrc && image.getAttribute("src") === expectedSrc) {
        colors.value = imageIconColors(image);
      }
    };
    if (typeof requestIdleCallback === "function") {
      requestIdleCallback(run, { timeout: 120 });
    } else {
      run();
    }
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
    if (props.kind === "command" && !systemSetting.value) {
      resolved.value = commandIcon(props.commandId) ?? props.src ?? null;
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
    if (systemSetting.value) {
      const darkMode = dark.value;
      cached = await cachedIconFetch(`sys:${darkMode ? 1 : 0}`, () =>
        host.systemSettingsIcon(requestSize, darkMode),
      );
    } else if (props.kind === "app" && props.appId) {
      const id = props.appId;
      const darkMode = dark.value;
      cached = await cachedIconFetch(`app:${id}:${darkMode ? 1 : 0}`, () =>
        host.appsIcon(id, requestSize, darkMode),
      );
    } else if (props.kind === "image-file" && props.token) {
      const tok = props.token;
      cached = await cachedIconFetch(`img:${tok}`, () => host.imagePreview(tok, requestSize));
    } else if (props.kind === "file" && props.token) {
      const tok = props.token;
      cached = await cachedIconFetch(`ftok:${tok}`, () => host.fileIcon(tok, requestSize));
    } else if (props.kind === "file" && props.path) {
      const filePath = props.path;
      cached = await cachedIconFetch(`fpath:${filePath}`, () =>
        host.filesIcon(filePath, requestSize),
      );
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
    class="sol-entity-icon inline-flex shrink-0 items-center justify-center"
    :style="{
      width: `${size}px`,
      height: `${size}px`,
      '--icon-size': `${size}px`,
      '--icon-background': colors?.background,
    }"
  >
    <span
      class="sol-entity-icon__surface inline-flex h-full w-full items-center justify-center overflow-hidden"
      :class="{
        'sol-entity-icon--tile': !thumbnail && !pluginAsset,
        'sol-entity-icon--plugin': pluginAsset,
        'sol-entity-icon--square': colors?.bounds,
      }"
    >
      <img
        v-if="resolved && !failed"
        :src="resolved"
        :alt="alt"
        :crossorigin="thumbnail || pluginAsset ? undefined : 'anonymous'"
        :style="imageStyle"
        class="sol-entity-icon__image object-contain"
        decoding="async"
        draggable="false"
        @load="adaptBackground"
        @error="fail"
      />
      <component
        :is="kind === 'command' ? Command : fallback"
        v-else
        :size="size * 0.6"
        weight="regular"
        class="sol-entity-icon__fallback text-muted-foreground"
        :role="alt ? 'img' : undefined"
        :aria-label="alt || undefined"
        :aria-hidden="alt ? undefined : true"
      />
    </span>
    <span v-if="dev" class="sol-entity-icon__dev" aria-hidden="true"
      ><span class="sr-only">DEV</span></span
    >
  </span>
</template>

<style scoped>
.sol-entity-icon {
  position: relative;
}

.sol-entity-icon__surface {
  position: relative;
}

.sol-entity-icon__dev {
  position: absolute;
  top: -2px;
  right: -2px;
  z-index: 1;
  width: 7px;
  height: 7px;
  border: 1.5px solid var(--background);
  border-radius: 9999px;
  background: #f59e0b;
  pointer-events: none;
}

.sol-entity-icon__image {
  width: 100%;
  height: 100%;
}

.sol-entity-icon--tile {
  border-radius: 23%;
  background: var(--icon-background, #f2f2f2);
}

.sol-entity-icon--plugin {
  border-radius: 23%;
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
  max-width: none;
  max-height: none;
}

.sol-entity-icon--tile .sol-entity-icon__fallback {
  color: #64748b;
}
</style>
