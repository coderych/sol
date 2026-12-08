<script setup lang="ts">
import type { HTMLAttributes } from "vue";
import { PhCheck, PhCopy, PhFileCode } from "@phosphor-icons/vue";
import { cn } from "cn";
import { computed, onBeforeUnmount, ref } from "vue";
import { highlightLine } from "../../../lib/highlight";
import { Button } from "../button";
import { ScrollArea } from "../scroll-area";

const props = withDefaults(
  defineProps<{
    /** 代码内容，保留原样缩进。 */
    code: string;
    /** 语言标识，同时作为没有文件名时的标题。 */
    language?: string;
    /** 顶部展示的文件名。 */
    filename?: string;
    /** 是否显示行号。 */
    showLineNumbers?: boolean;
    /** 代码区域最大高度，例如 `320px`。 */
    maxHeight?: string;
    class?: HTMLAttributes["class"];
  }>(),
  {
    language: "",
    filename: "",
    showLineNumbers: true,
    maxHeight: "",
  },
);

const lines = computed(() => {
  const text = props.code.replace(/\n+$/, "");
  return text ? text.split("\n") : [""];
});
const title = computed(() => props.filename || props.language || "code");
const highlighted = computed(() => lines.value.map((line) => highlightLine(line, props.language)));
const digitWidth = computed(() => String(lines.value.length).length);

const copied = ref(false);
let copyTimer: ReturnType<typeof setTimeout> | undefined;

async function copyCode(): Promise<void> {
  try {
    await navigator.clipboard.writeText(props.code);
    copied.value = true;
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      copied.value = false;
    }, 1500);
  } catch {
    copied.value = false;
  }
}

onBeforeUnmount(() => {
  if (copyTimer) clearTimeout(copyTimer);
});
</script>

<template>
  <figure
    data-slot="code-block"
    :class="
      cn(
        'group/code-block my-3 overflow-hidden rounded-[var(--card-radius)] border border-border/70 hover:border-border hover:bg-muted/40',
        props.class,
      )
    "
  >
    <figcaption class="flex h-8 items-center gap-1.5 border-b border-border/70 px-2.5">
      <PhFileCode class="size-3.5 shrink-0 text-muted-foreground" />
      <span class="min-w-0 flex-1 truncate font-mono text-xs text-muted-foreground">
        {{ title }}
      </span>
      <Button
        variant="ghost"
        size="icon-xs"
        class="shrink-0 text-muted-foreground opacity-0 transition-opacity duration-[250ms] ease-out group-hover/code-block:opacity-100 focus-visible:opacity-100"
        :aria-label="copied ? 'Copied' : 'Copy code'"
        @click="copyCode"
      >
        <PhCheck v-if="copied" class="size-3.5 text-primary" />
        <PhCopy v-else class="size-3.5" />
      </Button>
    </figcaption>

    <ScrollArea
      class="w-full bg-transparent"
      :style="maxHeight ? { maxHeight } : undefined"
      type="hover"
    >
      <pre
        class="min-w-max py-2.5 pr-1 font-mono text-xs leading-5"
      ><code data-slot="code-block-code"><span
            v-for="(line, index) in lines"
            :key="index"
            class="flex px-0"
          ><span
              v-if="showLineNumbers"
              class="shrink-0 select-none pr-3 pl-2.5 text-right tabular-nums text-muted-foreground/60"
              :style="{ width: `calc(${digitWidth}ch + 1.75rem)` }"
            >{{ index + 1 }}</span><span class="whitespace-pre pr-3 pl-1" v-html="highlighted[index] || ' '"></span></span></code></pre>
    </ScrollArea>
  </figure>
</template>
