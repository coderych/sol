<script setup lang="ts">
import { computed, ref } from "vue";
import { ScrollArea } from "@sol/ui";
import { renderMarkdownHtml } from "../lib/markdown.js";

const props = defineProps<{
  source: string;
}>();

const emit = defineEmits<{
  openLink: [href: string];
  copyCode: [code: string];
}>();

const scrollRef = ref<InstanceType<typeof ScrollArea> | null>(null);
const articleRef = ref<HTMLElement | null>(null);
const html = computed(() => renderMarkdownHtml(props.source));

function onClick(event: MouseEvent): void {
  const target = event.target as HTMLElement | null;
  if (!target) return;

  const copyBtn = target.closest<HTMLButtonElement>("[data-code-copy]");
  if (copyBtn) {
    const block = copyBtn.closest(".sol-md-code-block");
    const codeText = block?.querySelector("code")?.textContent ?? "";
    emit("copyCode", codeText);
    const label = copyBtn.querySelector("span");
    if (label) {
      const prev = label.textContent;
      label.textContent = "已复制";
      setTimeout(() => {
        label.textContent = prev || "复制";
      }, 1200);
    }
    return;
  }

  const link = target.closest<HTMLAnchorElement>("a[href]");
  if (link) {
    event.preventDefault();
    const href = link.getAttribute("href");
    if (href) emit("openLink", href);
  }
}

function scrollToLine(lineNumber: number): void {
  const root = articleRef.value;
  if (!root) return;
  const headings = Array.from(root.querySelectorAll<HTMLElement>("[data-line]"));
  if (!headings.length) return;
  let best = headings[0]!;
  for (const el of headings) {
    const line = Number(el.dataset.line ?? 0);
    if (line <= lineNumber) best = el;
    else break;
  }
  best.scrollIntoView({ behavior: "smooth", block: "start" });
}

defineExpose({ scrollToLine });
</script>

<template>
  <ScrollArea ref="scrollRef" class="sol-md-preview-scroll">
    <article ref="articleRef" class="sol-md-preview" @click="onClick" v-html="html" />
  </ScrollArea>
</template>
