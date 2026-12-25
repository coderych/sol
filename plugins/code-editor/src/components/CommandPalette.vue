<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import {
  PhArrowsClockwise,
  PhCaretRight,
  PhCommand,
  PhMagnifyingGlass,
  PhRepeat,
  PhTextAlignLeft,
} from "@phosphor-icons/vue";
import { ScrollArea } from "@sol/ui";
import type { FileKind } from "../lib/files.js";
import {
  parseQuickOpenQuery,
  scoreFuzzyMatch,
  type LineSearchMatch,
  type TextSearchOptions,
} from "../lib/search.js";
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
  kind?: FileKind;
  languageId?: string;
  isScratch?: boolean;
  match: LineSearchMatch;
}

interface GroupedSearchFile {
  fileId: string;
  fileName: string;
  subtitle: string;
  kind: FileKind;
  languageId?: string;
  isScratch: boolean;
  hits: Array<{ hit: ContentSearchHit; flatIndex: number }>;
}

const props = defineProps<{
  open: boolean;
  initialMode: "quick-open" | "commands" | "goto" | "search" | "replace";
  files: PaletteFileItem[];
  commands: PaletteCommandItem[];
  contentHits: ContentSearchHit[];
  searchingContent: boolean;
  replacingContent?: boolean;
  searchInvalidRegex?: boolean;
}>();

const emit = defineEmits<{
  close: [];
  openFile: [fileId: string, line: number | null];
  gotoLine: [line: number];
  searchContent: [payload: { query: string; options: TextSearchOptions }];
  replaceAll: [payload: { query: string; replacement: string; options: TextSearchOptions }];
  replaceFile: [
    payload: { fileId: string; query: string; replacement: string; options: TextSearchOptions },
  ];
  replaceHit: [
    payload: {
      hit: ContentSearchHit;
      query: string;
      replacement: string;
      options: TextSearchOptions;
    },
  ];
}>();

const inputRef = ref<HTMLInputElement | null>(null);
const replaceInputRef = ref<HTMLInputElement | null>(null);
const bodyRef = ref<HTMLElement | null>(null);
const query = ref("");
const replaceQuery = ref("");
const activeTab = ref<"quick" | "search">("quick");
const replaceExpanded = ref(false);
const caseSensitive = ref(false);
const wholeWord = ref(false);
const useRegexp = ref(false);
const selectedIndex = ref(0);

const searchOptions = computed<TextSearchOptions>(() => ({
  caseSensitive: caseSensitive.value,
  wholeWord: wholeWord.value,
  regexp: useRegexp.value,
}));

const groupedHits = computed<GroupedSearchFile[]>(() => {
  const groups: GroupedSearchFile[] = [];
  const byFile = new Map<string, GroupedSearchFile>();
  props.contentHits.forEach((hit, flatIndex) => {
    let group = byFile.get(hit.fileId);
    if (!group) {
      group = {
        fileId: hit.fileId,
        fileName: hit.fileName,
        subtitle: hit.subtitle,
        kind: hit.kind ?? "text",
        languageId: hit.languageId,
        isScratch: Boolean(hit.isScratch),
        hits: [],
      };
      byFile.set(hit.fileId, group);
      groups.push(group);
    }
    group.hits.push({ hit, flatIndex });
  });
  return groups;
});

watch(
  () => props.open,
  (isOpen) => {
    if (!isOpen) return;
    selectedIndex.value = 0;
    if (props.initialMode === "search" || props.initialMode === "replace") {
      activeTab.value = "search";
      replaceExpanded.value = props.initialMode === "replace";
      if (query.value.startsWith(">") || query.value.startsWith(":")) {
        query.value = "";
      }
      if (query.value) {
        emit("searchContent", { query: query.value, options: searchOptions.value });
      }
    } else {
      activeTab.value = "quick";
      replaceExpanded.value = false;
      query.value =
        props.initialMode === "commands" ? ">" : props.initialMode === "goto" ? ":" : "";
    }
    void nextTick(() => {
      if (props.initialMode === "replace" && query.value) {
        replaceInputRef.value?.focus();
        replaceInputRef.value?.select();
      } else {
        inputRef.value?.focus();
        inputRef.value?.setSelectionRange(query.value.length, query.value.length);
      }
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
watch([query, activeTab, caseSensitive, wholeWord, useRegexp], () => {
  selectedIndex.value = 0;
  if (activeTab.value !== "search") return;
  if (searchTimer) clearTimeout(searchTimer);
  const current = query.value;
  const opts = { ...searchOptions.value };
  searchTimer = setTimeout(() => {
    emit("searchContent", { query: current, options: opts });
  }, 150);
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

function triggerReplaceAll(): void {
  if (
    !query.value ||
    props.searchInvalidRegex ||
    props.replacingContent ||
    !props.contentHits.length
  ) {
    return;
  }
  emit("replaceAll", {
    query: query.value,
    replacement: replaceQuery.value,
    options: { ...searchOptions.value },
  });
}

function triggerReplaceFile(fileId: string): void {
  if (!query.value || props.searchInvalidRegex || props.replacingContent) return;
  emit("replaceFile", {
    fileId,
    query: query.value,
    replacement: replaceQuery.value,
    options: { ...searchOptions.value },
  });
}

function triggerReplaceHit(hit: ContentSearchHit): void {
  if (!query.value || props.searchInvalidRegex || props.replacingContent) return;
  emit("replaceHit", {
    hit,
    query: query.value,
    replacement: replaceQuery.value,
    options: { ...searchOptions.value },
  });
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
    if (listCount.value > 0) {
      selectedIndex.value = (selectedIndex.value + 1) % listCount.value;
      void nextTick(() => {
        bodyRef.value
          ?.querySelector<HTMLElement>(`[data-palette-index="${selectedIndex.value}"]`)
          ?.scrollIntoView({ block: "nearest" });
      });
    }
    return;
  }
  if (event.key === "ArrowUp") {
    event.preventDefault();
    if (listCount.value > 0) {
      selectedIndex.value = (selectedIndex.value - 1 + listCount.value) % listCount.value;
      void nextTick(() => {
        bodyRef.value
          ?.querySelector<HTMLElement>(`[data-palette-index="${selectedIndex.value}"]`)
          ?.scrollIntoView({ block: "nearest" });
      });
    }
    return;
  }
  if (event.key === "Enter") {
    if (document.activeElement === replaceInputRef.value) {
      event.preventDefault();
      triggerReplaceAll();
      return;
    }
    event.preventDefault();
    confirmSelection();
  }
}

function toggleReplaceBar(): void {
  replaceExpanded.value = !replaceExpanded.value;
  if (replaceExpanded.value) {
    void nextTick(() => replaceInputRef.value?.focus());
  } else {
    void nextTick(() => inputRef.value?.focus());
  }
}

function switchTab(next: "quick" | "search"): void {
  activeTab.value = next;
  if (next === "search" && (query.value.startsWith(">") || query.value.startsWith(":"))) {
    query.value = "";
  }
  if (next === "quick") {
    replaceExpanded.value = false;
  }
  void nextTick(() => inputRef.value?.focus());
}
</script>

<template>
  <div v-if="open" class="sol-palette-backdrop" @mousedown.self="emit('close')">
    <div class="sol-palette" role="dialog" aria-modal="true" @keydown="onKeydown">
      <div class="sol-palette-head">
        <button
          v-if="activeTab === 'search'"
          type="button"
          class="sol-find-expand"
          :title="replaceExpanded ? '收起替换' : '展开替换'"
          aria-label="展开或收起全文替换"
          @click="toggleReplaceBar"
        >
          <PhCaretRight
            class="size-3.5 transition-transform"
            :class="replaceExpanded ? 'rotate-90' : ''"
            aria-hidden="true"
          />
        </button>
        <PhMagnifyingGlass
          v-else
          class="size-4 shrink-0 text-muted-foreground"
          aria-hidden="true"
        />
        <input
          ref="inputRef"
          v-model="query"
          type="text"
          data-sol-search-input
          class="sol-palette-input"
          :class="{ 'text-destructive': activeTab === 'search' && searchInvalidRegex }"
          :placeholder="
            activeTab === 'search'
              ? '在工作区、草稿与临时文件中全文搜索…'
              : '输入文件名快速打开，输入 > 执行命令，输入 :行号 跳转…'
          "
          spellcheck="false"
        />
        <div v-if="activeTab === 'search'" class="sol-find-flags">
          <button
            type="button"
            class="sol-find-flag"
            :class="{ 'is-active': caseSensitive }"
            title="区分大小写"
            @click="caseSensitive = !caseSensitive"
          >
            Aa
          </button>
          <button
            type="button"
            class="sol-find-flag"
            :class="{ 'is-active': wholeWord }"
            title="全词匹配"
            @click="wholeWord = !wholeWord"
          >
            W
          </button>
          <button
            type="button"
            class="sol-find-flag"
            :class="{ 'is-active': useRegexp }"
            title="使用正则表达式"
            @click="useRegexp = !useRegexp"
          >
            .*
          </button>
        </div>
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

      <div v-if="activeTab === 'search' && replaceExpanded" class="sol-palette-replace-bar">
        <PhRepeat class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        <input
          ref="replaceInputRef"
          v-model="replaceQuery"
          type="text"
          class="sol-palette-replace-input"
          placeholder="替换为…（回车执行全部替换）"
          spellcheck="false"
        />
        <button
          type="button"
          class="sol-palette-replace-btn"
          :disabled="!query || !contentHits.length || searchInvalidRegex || replacingContent"
          @click="triggerReplaceAll"
        >
          {{ replacingContent ? "替换中…" : "全部替换" }}
        </button>
      </div>

      <ScrollArea class="min-h-0 flex-auto">
        <div ref="bodyRef" class="sol-palette-body">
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
              :data-palette-index="idx"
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
              :data-palette-index="idx"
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

          <!-- Full-Text Content Search & Replace -->
          <template v-else>
            <div v-if="!query" class="sol-palette-empty">
              输入关键词以全文检索草稿、临时文件与已打开工作区中的代码和文本
            </div>
            <div v-else-if="searchInvalidRegex" class="sol-palette-empty text-destructive">
              正则表达式语法无效，请检查表达式
            </div>
            <div v-else-if="searchingContent" class="sol-palette-empty">正在检索工作区文件…</div>
            <template v-else>
              <div v-for="group in groupedHits" :key="group.fileId" class="sol-palette-file-group">
                <div class="sol-palette-file-header">
                  <button
                    type="button"
                    class="sol-palette-file-link"
                    @click="
                      emit('openFile', group.fileId, group.hits[0]?.hit.match.line ?? null);
                      emit('close');
                    "
                  >
                    <FileTypeIcon
                      :kind="group.kind"
                      :language-id="group.languageId"
                      :name="group.fileName"
                      :is-scratch="group.isScratch"
                    />
                    <span class="shrink-0 font-medium text-foreground">{{ group.fileName }}</span>
                    <span class="min-w-0 flex-1 truncate text-[11px] text-muted-foreground">{{
                      group.subtitle
                    }}</span>
                    <span class="sol-palette-file-badge">{{ group.hits.length }}</span>
                  </button>
                  <button
                    v-if="replaceExpanded"
                    type="button"
                    class="sol-palette-inline-action"
                    :disabled="replacingContent"
                    title="替换此文件中的全部匹配"
                    @click.stop="triggerReplaceFile(group.fileId)"
                  >
                    <PhRepeat class="size-3" aria-hidden="true" />
                    <span>替换此文件</span>
                  </button>
                </div>

                <div class="sol-palette-file-hits">
                  <div
                    v-for="{ hit, flatIndex } in group.hits"
                    :key="hit.id"
                    class="sol-palette-hit-row"
                    :class="{ 'is-selected': flatIndex === selectedIndex }"
                    :data-palette-index="flatIndex"
                    @mouseenter="selectedIndex = flatIndex"
                  >
                    <button
                      type="button"
                      class="sol-palette-hit-main"
                      @click="
                        selectedIndex = flatIndex;
                        confirmSelection();
                      "
                    >
                      <span class="sol-palette-lineno">{{ hit.match.line }}</span>
                      <span class="sol-palette-snippet">
                        <span>{{ hit.match.preview.slice(0, hit.match.matchStart) }}</span>
                        <mark class="sol-search-mark" :class="{ 'is-replaced': replaceExpanded }">{{
                          hit.match.preview.slice(hit.match.matchStart, hit.match.matchEnd)
                        }}</mark
                        ><span v-if="replaceExpanded" class="sol-replace-preview">{{
                          replaceQuery
                        }}</span>
                        <span>{{ hit.match.preview.slice(hit.match.matchEnd) }}</span>
                      </span>
                    </button>
                    <button
                      v-if="replaceExpanded"
                      type="button"
                      class="sol-palette-hit-replace"
                      :disabled="replacingContent"
                      title="仅替换这一处"
                      aria-label="仅替换这一处"
                      @click.stop="triggerReplaceHit(hit)"
                    >
                      <PhArrowsClockwise class="size-3" aria-hidden="true" />
                    </button>
                  </div>
                </div>
              </div>
              <div v-if="!groupedHits.length" class="sol-palette-empty">未找到匹配内容</div>
            </template>
          </template>
        </div>
      </ScrollArea>

      <div class="sol-palette-footer">
        <div class="flex items-center gap-3">
          <span><kbd class="sol-kbd">↑↓</kbd> 选择</span>
          <span><kbd class="sol-kbd">Enter</kbd> 打开</span>
          <span><kbd class="sol-kbd">Esc</kbd> 关闭</span>
        </div>
        <span v-if="activeTab === 'search' && groupedHits.length > 0" class="tabular-nums">
          {{ groupedHits.length }} 个文件 · {{ contentHits.length }} 处匹配
        </span>
        <span v-else-if="listCount > 0" class="tabular-nums">{{ listCount }} 项</span>
      </div>
    </div>
  </div>
</template>
