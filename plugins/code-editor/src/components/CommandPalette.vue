<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { ScrollArea } from "@sol/ui";
import { PhCommand, PhMagnifyingGlass, PhTextAlignLeft } from "@phosphor-icons/vue";
import type { FileKind } from "../lib/files.js";
import { parseQuickOpenQuery, scoreFuzzyMatch, type LineSearchMatch } from "../lib/search.js";
import FileTypeIcon from "./FileTypeIcon.vue";

export interface PaletteFileItem {
  id: string;
  name: string;
  subtitle: string;
  kind: FileKind;
  isScratch: boolean;
  languageId?: string;
}

export interface PaletteCommandItem {
  id: string;
  label: string;
  hint?: string;
  shortcut?: string;
  run: () => void;
}

export interface ContentSearchHit {
  id: string;
  fileId: string;
  fileName: string;
  subtitle: string;
  match: LineSearchMatch;
}

const props = defineProps<{
  open: boolean;
  initialMode: "quick-open" | "commands" | "goto" | "search";
  files: PaletteFileItem[];
  commands: PaletteCommandItem[];
  contentHits: ContentSearchHit[];
  searchingContent: boolean;
}>();

const emit = defineEmits<{
  close: [];
  openFile: [fileId: string, line: number | null];
  gotoLine: [line: number];
  searchContent: [query: string];
}>();

const inputRef = ref<HTMLInputElement | null>(null);
const query = ref("");
const activeTab = ref<"quick" | "search">("quick");
const selectedIndex = ref(0);

watch(
  () => props.open,
  (isOpen) => {
    if (!isOpen) return;
    selectedIndex.value = 0;
    if (props.initialMode === "search") {
      activeTab.value = "search";
      query.value = "";
    } else {
      activeTab.value = "quick";
      query.value =
        props.initialMode === "commands" ? ">" : props.initialMode === "goto" ? ":" : "";
    }
    void nextTick(() => {
      inputRef.value?.focus();
      inputRef.value?.setSelectionRange(query.value.length, query.value.length);
    });
  },
);

const parsed = computed(() => parseQuickOpenQuery(query.value));

const matchedFiles = computed(() => {
  if (activeTab.value !== "quick" || parsed.value.mode !== "files") return [];
  const q = parsed.value.query;
  if (!q) return props.files.slice(0, 60);
  const scored: Array<{ item: PaletteFileItem; score: number }> = [];
  for (const item of props.files) {
    const score = scoreFuzzyMatch(q, `${item.subtitle} ${item.name}`);
    if (score !== null) scored.push({ item, score });
  }
  scored.sort((a, b) => b.score - a.score);
  return scored.slice(0, 60).map((entry) => entry.item);
});

const matchedCommands = computed(() => {
  if (activeTab.value !== "quick" || parsed.value.mode !== "commands") return [];
  const q = parsed.value.query;
  if (!q) return props.commands;
  const scored: Array<{ item: PaletteCommandItem; score: number }> = [];
  for (const item of props.commands) {
    const score = scoreFuzzyMatch(q, `${item.label} ${item.hint ?? ""}`);
    if (score !== null) scored.push({ item, score });
  }
  scored.sort((a, b) => b.score - a.score);
  return scored.map((entry) => entry.item);
});

const listCount = computed(() => {
  if (activeTab.value === "search") return props.contentHits.length;
  if (parsed.value.mode === "goto") return parsed.value.line ? 1 : 0;
  if (parsed.value.mode === "commands") return matchedCommands.value.length;
  return matchedFiles.value.length;
});

let searchTimer: ReturnType<typeof setTimeout> | null = null;
watch([query, activeTab], () => {
  selectedIndex.value = 0;
  if (activeTab.value !== "search") return;
  if (searchTimer) clearTimeout(searchTimer);
  const current = query.value;
  searchTimer = setTimeout(() => {
    emit("searchContent", current);
  }, 160);
});

function confirmSelection(): void {
  if (activeTab.value === "search") {
    const hit = props.contentHits[selectedIndex.value];
    if (!hit) return;
    emit("openFile", hit.fileId, hit.match.line);
    emit("close");
    return;
  }
  if (parsed.value.mode === "goto") {
    if (parsed.value.line) {
      emit("gotoLine", parsed.value.line);
      emit("close");
    }
    return;
  }
  if (parsed.value.mode === "commands") {
    const cmd = matchedCommands.value[selectedIndex.value];
    if (!cmd) return;
    emit("close");
    cmd.run();
    return;
  }
  const file = matchedFiles.value[selectedIndex.value];
  if (!file) return;
  emit("openFile", file.id, parsed.value.line);
  emit("close");
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    emit("close");
    return;
  }
  if (event.key === "ArrowDown") {
    event.preventDefault();
    if (listCount.value > 0) selectedIndex.value = (selectedIndex.value + 1) % listCount.value;
    return;
  }
  if (event.key === "ArrowUp") {
    event.preventDefault();
    if (listCount.value > 0)
      selectedIndex.value = (selectedIndex.value - 1 + listCount.value) % listCount.value;
    return;
  }
  if (event.key === "Enter") {
    event.preventDefault();
    confirmSelection();
  }
}

function switchTab(next: "quick" | "search"): void {
  activeTab.value = next;
  if (next === "search" && (query.value.startsWith(">") || query.value.startsWith(":"))) {
    query.value = "";
  }
  void nextTick(() => inputRef.value?.focus());
}
</script>

<template>
  <div v-if="open" class="sol-palette-backdrop" @mousedown.self="emit('close')">
    <div class="sol-palette" role="dialog" aria-modal="true" @keydown="onKeydown">
      <div class="sol-palette-head">
        <PhMagnifyingGlass class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        <input
          ref="inputRef"
          v-model="query"
          type="text"
          class="sol-palette-input"
          :placeholder="
            activeTab === 'search'
              ? '在所有草稿和工作区文本文件中搜索内容…'
              : '输入文件名快速打开，输入 > 执行命令，输入 :行号 跳转…'
          "
          spellcheck="false"
        />
        <div class="sol-segmented">
          <button
            type="button"
            class="sol-segment"
            :class="{ 'is-active': activeTab === 'quick' }"
            @click="switchTab('quick')"
          >
            快速跳转
          </button>
          <button
            type="button"
            class="sol-segment"
            :class="{ 'is-active': activeTab === 'search' }"
            @click="switchTab('search')"
          >
            全文搜索
          </button>
        </div>
      </div>

      <ScrollArea class="sol-palette-body" type="auto">
        <div class="sol-palette-body-inner">
          <!-- Goto Line -->
          <template v-if="activeTab === 'quick' && parsed.mode === 'goto'">
            <button
              v-if="parsed.line"
              type="button"
              class="sol-palette-row is-selected"
              @click="confirmSelection"
            >
              <PhTextAlignLeft class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="font-medium">跳转到第 {{ parsed.line }} 行</span>
            </button>
            <div v-else class="sol-palette-empty">输入正整数行号（例如 :42）并按回车跳转</div>
          </template>

          <!-- Command Palette -->
          <template v-else-if="activeTab === 'quick' && parsed.mode === 'commands'">
            <button
              v-for="(cmd, idx) in matchedCommands"
              :key="cmd.id"
              type="button"
              class="sol-palette-row"
              :class="{ 'is-selected': idx === selectedIndex }"
              @mouseenter="selectedIndex = idx"
              @click="confirmSelection"
            >
              <PhCommand class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate text-left">{{ cmd.label }}</span>
              <span v-if="cmd.hint" class="text-xs text-muted-foreground">{{ cmd.hint }}</span>
              <kbd v-if="cmd.shortcut" class="sol-kbd">{{ cmd.shortcut }}</kbd>
            </button>
            <div v-if="!matchedCommands.length" class="sol-palette-empty">没有匹配的命令</div>
          </template>

          <!-- Quick Open Files -->
          <template v-else-if="activeTab === 'quick'">
            <button
              v-for="(file, idx) in matchedFiles"
              :key="file.id"
              type="button"
              class="sol-palette-row"
              :class="{ 'is-selected': idx === selectedIndex }"
              @mouseenter="selectedIndex = idx"
              @click="confirmSelection"
            >
              <FileTypeIcon
                :kind="file.kind"
                :language-id="file.languageId"
                :name="file.name"
                :is-scratch="file.isScratch"
              />
              <span class="shrink-0 font-medium">{{ file.name }}</span>
              <span class="min-w-0 flex-1 truncate text-xs text-muted-foreground">{{
                file.subtitle
              }}</span>
            </button>
            <div v-if="!matchedFiles.length" class="sol-palette-empty">没有匹配的文件或草稿</div>
          </template>

          <!-- Full-Text Content Search -->
          <template v-else>
            <div v-if="!query.trim()" class="sol-palette-empty">
              输入关键词以检索草稿和已打开工作区中的代码与文本
            </div>
            <div v-else-if="searchingContent" class="sol-palette-empty">正在检索工作区文件…</div>
            <template v-else>
              <button
                v-for="(hit, idx) in contentHits"
                :key="hit.id"
                type="button"
                class="sol-palette-hit"
                :class="{ 'is-selected': idx === selectedIndex }"
                @mouseenter="selectedIndex = idx"
                @click="confirmSelection"
              >
                <div class="flex items-center gap-2 text-xs">
                  <span class="font-medium text-foreground">{{ hit.fileName }}</span>
                  <span class="text-muted-foreground">第 {{ hit.match.line }} 行</span>
                  <span class="min-w-0 flex-1 truncate text-muted-foreground/80">{{
                    hit.subtitle
                  }}</span>
                </div>
                <div class="sol-palette-snippet">
                  <span>{{ hit.match.preview.slice(0, hit.match.matchStart) }}</span>
                  <mark class="sol-search-mark">{{
                    hit.match.preview.slice(hit.match.matchStart, hit.match.matchEnd)
                  }}</mark>
                  <span>{{ hit.match.preview.slice(hit.match.matchEnd) }}</span>
                </div>
              </button>
              <div v-if="!contentHits.length" class="sol-palette-empty">未找到匹配内容</div>
            </template>
          </template>
        </div>
      </ScrollArea>
    </div>
  </div>
</template>
