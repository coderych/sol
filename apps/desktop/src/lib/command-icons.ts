import type { Component } from "vue";
import {
  PhArrowsClockwise as FolderSync,
  PhArrowSquareOut as ExternalLink,
  PhCommand as Command,
  PhCompass as Compass,
  PhCopy as Copy,
  PhFileText as FileText,
  PhFolderOpen as FolderOpen,
  PhGearSix as Settings,
  PhGlobe as Globe,
  PhInfo as Info,
  PhLightning as Zap,
  PhPuzzlePiece as PuzzlePiece,
  PhScan as ScanSearch,
  PhScroll as ScrollText,
  PhSignOut as LogOut,
  PhSlidersHorizontal as Sliders,
  PhSquaresFour as LayoutGrid,
  PhTrash as Trash2,
} from "@phosphor-icons/vue";

interface CommandIcon {
  component: Component;
  color: string;
  gradient: readonly [string, string];
  darkColor: string;
}

/** Phosphor 开源图标（duotone + 方案 A 双色微渐变底板），与官方插件 App Icon 视觉统一。 */
const commandIcons: Readonly<Record<string, CommandIcon>> = {
  "sol:plugins": {
    component: PuzzlePiece,
    color: "#0f766e",
    gradient: ["#2dd4bf", "#0f766e"],
    darkColor: "#5eead4",
  },
  "sol:quick-center": {
    component: Zap,
    color: "#d97706",
    gradient: ["#fbbf24", "#d97706"],
    darkColor: "#fbbf24",
  },
  "sol:config": {
    component: Sliders,
    color: "#ca8a04",
    gradient: ["#facc15", "#b45309"],
    darkColor: "#facc15",
  },
  "sol:logs": {
    component: ScrollText,
    color: "#475569",
    gradient: ["#64748b", "#334155"],
    darkColor: "#94a3b8",
  },
  "sol:about": {
    component: Info,
    color: "#0284c7",
    gradient: ["#38bdf8", "#0284c7"],
    darkColor: "#38bdf8",
  },
  "sol:settings": {
    component: Settings,
    color: "#4f46e5",
    gradient: ["#818cf8", "#4f46e5"],
    darkColor: "#818cf8",
  },
  "sol:rescan": {
    component: ScanSearch,
    color: "#0891b2",
    gradient: ["#22d3ee", "#0e7490"],
    darkColor: "#22d3ee",
  },
  "sol:rescan-files": {
    component: FolderSync,
    color: "#0d9488",
    gradient: ["#2dd4bf", "#0d9488"],
    darkColor: "#2dd4bf",
  },
  "sol:clear-cache": {
    component: Trash2,
    color: "#ea580c",
    gradient: ["#fb923c", "#ea580c"],
    darkColor: "#fb923c",
  },
  "sol:toggle-display": {
    component: LayoutGrid,
    color: "#9333ea",
    gradient: ["#c084fc", "#7e22ce"],
    darkColor: "#c084fc",
  },
  "sol:open-url": {
    component: Globe,
    color: "#059669",
    gradient: ["#34d399", "#059669"],
    darkColor: "#34d399",
  },
  "sol:reveal-path": {
    component: Compass,
    color: "#65a30d",
    gradient: ["#a3e635", "#4d7c0f"],
    darkColor: "#a3e635",
  },
  "sol:open-path": {
    component: ExternalLink,
    color: "#ca8a04",
    gradient: ["#facc15", "#ca8a04"],
    darkColor: "#facc15",
  },
  "sol:open-file": {
    component: FileText,
    color: "#0284c7",
    gradient: ["#60a5fa", "#0284c7"],
    darkColor: "#38bdf8",
  },
  "sol:open-directory": {
    component: FolderOpen,
    color: "#ca8a04",
    gradient: ["#fbbf24", "#b45309"],
    darkColor: "#facc15",
  },
  "sol:copy-path": {
    component: Copy,
    color: "#c026d3",
    gradient: ["#e879f9", "#a21caf"],
    darkColor: "#e879f9",
  },
  "sol:quit": {
    component: LogOut,
    color: "#dc2626",
    gradient: ["#fb7185", "#be123c"],
    darkColor: "#f87171",
  },
};

export function commandIcon(commandId?: string): CommandIcon {
  if (commandId?.startsWith("sol:system:")) return commandIcons["sol:settings"]!;
  return (
    commandIcons[commandId ?? ""] ?? {
      component: Command,
      color: "#475569",
      gradient: ["#64748b", "#334155"],
      darkColor: "#94a3b8",
    }
  );
}
