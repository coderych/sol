import type { Component } from "vue";
import {
  PhAppWindow as AppWindow,
  PhCommand as Command,
  PhCopy as Copy,
  PhArrowSquareOut as ExternalLink,
  PhFile as File,
  PhFolderOpen as FolderOpen,
  PhGearSix as FolderCog,
  PhFolderOpen as FolderSearch,
  PhArrowsClockwise as FolderSync,
  PhGlobe as Globe,
  PhInfo as Info,
  PhSquaresFour as LayoutGrid,
  PhSignOut as LogOut,
  PhPushPin as Pin,
  PhPuzzlePiece as PuzzlePiece,
  PhRocketLaunch as Rocket,
  PhScan as ScanSearch,
  PhScroll as ScrollText,
  PhMagnifyingGlass as Search,
  PhGearSix as Settings,
  PhTrash as Trash2,
  PhLightning as Zap,
} from "@phosphor-icons/vue";

interface CommandIcon {
  component: Component;
  color: string;
  darkColor: string;
}

/** Phosphor 开源图标：https://phosphoricons.com/（MIT）；深色主题使用较亮的同色系。 */
const commandIcons: Readonly<Record<string, CommandIcon>> = {
  "sol:show": { component: AppWindow, color: "#2563eb", darkColor: "#60a5fa" },
  "sol:plugins": { component: PuzzlePiece, color: "#0f766e", darkColor: "#5eead4" },
  "sol:quick-center": { component: Zap, color: "#d97706", darkColor: "#fbbf24" },
  "sol:toggle-top": { component: Pin, color: "#e11d48", darkColor: "#fb7185" },
  "sol:toggle-autostart": { component: Rocket, color: "#16a34a", darkColor: "#4ade80" },
  "sol:config": { component: FolderCog, color: "#ca8a04", darkColor: "#facc15" },
  "sol:logs": { component: ScrollText, color: "#475569", darkColor: "#94a3b8" },
  "sol:about": { component: Info, color: "#0284c7", darkColor: "#38bdf8" },
  "sol:settings": { component: Settings, color: "#4f46e5", darkColor: "#818cf8" },
  "sol:settings-detached": { component: ExternalLink, color: "#7c3aed", darkColor: "#a78bfa" },
  "sol:rescan": { component: ScanSearch, color: "#0891b2", darkColor: "#22d3ee" },
  "sol:rescan-files": { component: FolderSync, color: "#0d9488", darkColor: "#2dd4bf" },
  "sol:clear-cache": { component: Trash2, color: "#ea580c", darkColor: "#fb923c" },
  "sol:toggle-display": { component: LayoutGrid, color: "#9333ea", darkColor: "#c084fc" },
  "sol:open-url": { component: Globe, color: "#059669", darkColor: "#34d399" },
  "sol:copy-text": { component: Copy, color: "#c026d3", darkColor: "#e879f9" },
  "sol:reveal-path": { component: FolderSearch, color: "#65a30d", darkColor: "#a3e635" },
  "sol:open-path": { component: FolderOpen, color: "#ca8a04", darkColor: "#facc15" },
  "sol:open-file": { component: File, color: "#0284c7", darkColor: "#38bdf8" },
  "sol:open-directory": { component: FolderOpen, color: "#ca8a04", darkColor: "#facc15" },
  "sol:copy-path": { component: Copy, color: "#c026d3", darkColor: "#e879f9" },
  "sol:quit": { component: LogOut, color: "#dc2626", darkColor: "#f87171" },
  "sol:search": { component: Search, color: "#0369a1", darkColor: "#7dd3fc" },
};

export function commandIcon(commandId?: string): CommandIcon {
  if (commandId?.startsWith("sol:system:")) return commandIcons["sol:settings"]!;
  return (
    commandIcons[commandId ?? ""] ?? {
      component: Command,
      color: "#475569",
      darkColor: "#94a3b8",
    }
  );
}
