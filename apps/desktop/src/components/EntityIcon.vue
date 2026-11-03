<script setup lang="ts">
import { useTheme } from "@/composables/use-theme";
import { ref, watch } from "vue";
import { assetUrl, host } from "@/lib/host";

const props = withDefaults(
  defineProps<{
    kind: "app" | "file" | "image" | "image-file" | "host" | "plugin";
    appId?: string;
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
const resolved = ref<string | null>(null);
const failed = ref(false);
let requestToken = 0;

async function fail(): Promise<void> {
  resolved.value = null;
  failed.value = true;
}

async function resolve(): Promise<void> {
  const token = ++requestToken;
  failed.value = false;
  resolved.value = null;
  // 统一请求 96px：列表/聚合/胶囊共享同一份缓存，避免同图标多尺寸重复。
  const requestSize = 96;

  try {
    if (props.kind === "host") {
      resolved.value = "/app-icon.png";
      return;
    }
    if (props.kind === "plugin") {
      resolved.value = props.src ?? null;
      failed.value = !props.src;
      return;
    }
    if (props.kind === "image") {
      resolved.value = assetUrl(props.thumbPath ?? props.path);
      return;
    }
    let cached: string | null = null;
    if (props.kind === "app" && props.appId) {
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

watch(
  () => [
    props.kind,
    props.appId,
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
    class="inline-flex shrink-0 items-center justify-center overflow-hidden"
    :style="{ width: `${size}px`, height: `${size}px` }"
  >
    <img
      v-if="resolved && !failed"
      :src="resolved"
      :alt="alt"
      class="h-full w-full object-contain"
      draggable="false"
      @error="fail"
    />
    <span v-else class="block h-full w-full rounded-[4px] bg-muted/70" aria-hidden="true" />
  </span>
</template>
