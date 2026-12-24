<script setup lang="ts">
import { computed, type Component } from "vue";
import {
  PhBinary,
  PhBracketsCurly,
  PhCode,
  PhCoffee,
  PhCube,
  PhFileAudio,
  PhFileC,
  PhFileCode,
  PhFileCpp,
  PhFileCSharp,
  PhFileCss,
  PhFileCsv,
  PhFileDoc,
  PhFileHtml,
  PhFileImage,
  PhFileIni,
  PhFileJpg,
  PhFileJs,
  PhFileJsx,
  PhFileLock,
  PhFileMd,
  PhFilePdf,
  PhFilePng,
  PhFilePpt,
  PhFilePy,
  PhFileRs,
  PhFileSql,
  PhFileSvg,
  PhFileText,
  PhFileTs,
  PhFileTsx,
  PhFileTxt,
  PhFileVideo,
  PhFileVue,
  PhFileXls,
  PhFileZip,
  PhNotePencil,
  PhTerminalWindow,
} from "@phosphor-icons/vue";
import { classifyFileName, type FileKind } from "../lib/files.js";
import { AUTO_LANGUAGE_ID, detectLanguageId, getLanguageOption } from "../lib/languages.js";

const props = withDefaults(
  defineProps<{
    kind?: FileKind;
    languageId?: string;
    name?: string;
    isScratch?: boolean;
    iconClass?: string;
  }>(),
  {
    kind: undefined,
    languageId: undefined,
    name: "",
    isScratch: false,
    iconClass: "size-3.5 shrink-0",
  },
);

const resolvedKind = computed<FileKind>(
  () => props.kind ?? (props.name ? classifyFileName(props.name) : "text"),
);

const resolvedLanguage = computed<string>(() => {
  if (props.languageId && props.languageId !== AUTO_LANGUAGE_ID) {
    return props.languageId;
  }
  return props.name ? detectLanguageId(props.name) : "plain";
});

const lowerName = computed(() => props.name.trim().toLowerCase());

interface ResolvedIcon {
  component: Component;
  color?: string;
  muted?: boolean;
}

const resolved = computed<ResolvedIcon>(() => {
  const kind = resolvedKind.value;
  const name = lowerName.value;

  if (kind === "svg") return { component: PhFileSvg, color: "#10b981" };
  if (kind === "image") {
    if (name.endsWith(".png")) return { component: PhFilePng, color: "#10b981" };
    if (name.endsWith(".jpg") || name.endsWith(".jpeg")) {
      return { component: PhFileJpg, color: "#10b981" };
    }
    return { component: PhFileImage, color: "#10b981" };
  }
  if (kind === "pdf") return { component: PhFilePdf, color: "#f43f5e" };
  if (kind === "audio") return { component: PhFileAudio, color: "#a855f7" };
  if (kind === "video") return { component: PhFileVideo, color: "#0ea5e9" };
  if (kind === "binary") {
    if (/\.(zip|tar|gz|tgz|7z|rar|bz2|xz)$/.test(name)) {
      return { component: PhFileZip, color: "#eab308" };
    }
    if (/\.(doc|docx)$/.test(name)) return { component: PhFileDoc, color: "#3b82f6" };
    if (/\.(xls|xlsx)$/.test(name)) return { component: PhFileXls, color: "#22c55e" };
    if (/\.(ppt|pptx)$/.test(name)) return { component: PhFilePpt, color: "#f97316" };
    return { component: PhBinary, muted: true };
  }

  // 特殊文件名优先匹配
  if (name.endsWith(".csv") || name.endsWith(".tsv")) {
    return { component: PhFileCsv, color: "#22c55e" };
  }
  if (
    name.endsWith(".lock") ||
    name === "package-lock.json" ||
    name === "pnpm-lock.yaml" ||
    name === "yarn.lock"
  ) {
    return { component: PhFileLock, color: "#94a3b8" };
  }
  if (name === ".env" || name.startsWith(".env.") || /\.(ini|cfg|conf)$/.test(name)) {
    return { component: PhFileIni, color: "#f59e0b" };
  }

  const lang = resolvedLanguage.value;
  const accent = getLanguageOption(lang)?.accentColor;

  switch (lang) {
    case "json":
      return { component: PhBracketsCurly, color: accent ?? "#eab308" };
    case "typescript":
      return { component: PhFileTs, color: accent ?? "#3178c6" };
    case "tsx":
      return { component: PhFileTsx, color: accent ?? "#38bdf8" };
    case "javascript":
      return { component: PhFileJs, color: accent ?? "#facc15" };
    case "jsx":
      return { component: PhFileJsx, color: accent ?? "#fbbf24" };
    case "vue":
      return { component: PhFileVue, color: accent ?? "#41b883" };
    case "html":
      return { component: PhFileHtml, color: accent ?? "#f97316" };
    case "css":
    case "scss":
    case "less":
      return { component: PhFileCss, color: accent ?? "#a855f7" };
    case "python":
      return { component: PhFilePy, color: accent ?? "#3b82f6" };
    case "rust":
      return { component: PhFileRs, color: accent ?? "#f97316" };
    case "sql":
      return { component: PhFileSql, color: accent ?? "#0ea5e9" };
    case "markdown":
      return { component: PhFileMd, color: accent ?? "#60a5fa" };
    case "c":
      return { component: PhFileC, color: accent ?? "#64748b" };
    case "cpp":
      return { component: PhFileCpp, color: accent ?? "#6366f1" };
    case "csharp":
      return { component: PhFileCSharp, color: accent ?? "#8b5cf6" };
    case "java":
      return { component: PhCoffee, color: accent ?? "#f59e0b" };
    case "shell":
    case "powershell":
      return { component: PhTerminalWindow, color: accent ?? "#22c55e" };
    case "yaml":
    case "toml":
    case "properties":
      return { component: PhFileIni, color: accent ?? "#ec4899" };
    case "dockerfile":
      return { component: PhCube, color: accent ?? "#0ea5e9" };
    case "xml":
      return { component: PhCode, color: accent ?? "#fb923c" };
    case "plain":
      if (props.isScratch) return { component: PhNotePencil, muted: true };
      if (name.endsWith(".txt")) return { component: PhFileTxt, muted: true };
      return { component: PhFileText, muted: true };
    default:
      return { component: PhFileCode, color: accent, muted: !accent };
  }
});
</script>

<template>
  <component
    :is="resolved.component"
    :class="[iconClass, resolved.muted ? 'text-muted-foreground' : '']"
    :style="resolved.color ? { color: resolved.color } : undefined"
    aria-hidden="true"
  />
</template>
