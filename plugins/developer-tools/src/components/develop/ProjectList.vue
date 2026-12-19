<script setup lang="ts">
import {
  PhArrowSquareOut,
  PhDotsThree,
  PhFolderOpen,
  PhPlus,
  PhTrash,
  PhWarningCircle,
  PhWrench,
} from "@phosphor-icons/vue";
import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  ScrollArea,
} from "@sol/ui";
import { t } from "../../lib/i18n";
import type { ProjectRecord } from "../../lib/projects";

defineProps<{
  projects: ProjectRecord[];
  selected: string | null;
  busy: boolean;
}>();

defineEmits<{
  create: [];
  open: [];
  select: [root: string];
  reveal: [project: ProjectRecord];
  remove: [project: ProjectRecord];
}>();
</script>

<template>
  <aside class="flex h-full w-[200px] shrink-0 flex-col border-r border-border bg-sidebar">
    <div class="grid gap-2 p-2">
      <Button size="sm" :disabled="busy" @click="$emit('create')">
        <PhPlus class="size-3.5" />{{ t("app.new") }}
      </Button>
      <Button variant="outline" size="sm" :disabled="busy" @click="$emit('open')">
        <PhFolderOpen class="size-3.5" />{{ t("app.open") }}
      </Button>
    </div>
    <div class="mx-2 flex items-center justify-between px-1.5 pt-2 pb-1.5">
      <p class="text-xs font-medium text-muted-foreground">{{ t("app.projects") }}</p>
      <span v-if="projects.length" class="text-[10px] tabular-nums text-muted-foreground/70">
        {{ projects.length }}
      </span>
    </div>
    <ScrollArea :horizontal="false" class="min-h-0 flex-1">
      <div class="w-full min-w-0 px-2 pb-2">
        <div
          v-if="!projects.length"
          class="mx-auto flex max-w-[212px] flex-col items-center gap-1.5 px-2 py-10 text-center"
        >
          <span
            class="mb-0.5 flex size-9 items-center justify-center rounded-xl bg-muted text-muted-foreground"
          >
            <PhWrench class="size-4" weight="fill" />
          </span>
          <p class="text-xs font-medium">{{ t("list.empty") }}</p>
          <p class="text-xs leading-relaxed text-muted-foreground">{{ t("list.emptyHint") }}</p>
        </div>
        <div
          v-for="project in projects"
          :key="project.root"
          role="button"
          tabindex="0"
          class="group relative flex h-10 w-full min-w-0 cursor-default items-center gap-2 overflow-hidden rounded-lg border px-2 text-left transition-[background-color,border-color,box-shadow] duration-[110ms]"
          :class="
            selected === project.root
              ? 'border-border bg-card shadow-[var(--shadow-xs)]'
              : 'border-transparent hover:bg-sidebar-accent'
          "
          @click="$emit('select', project.root)"
          @keydown.enter.prevent="$emit('select', project.root)"
          @keydown.space.prevent="$emit('select', project.root)"
        >
          <img
            v-if="project.iconUrl"
            :src="project.iconUrl"
            alt=""
            class="size-7 shrink-0 rounded-md object-cover"
          />
          <span
            v-else
            class="flex size-7 shrink-0 items-center justify-center rounded-md bg-muted text-xs font-semibold text-muted-foreground"
          >
            {{ (project.name || "?").slice(0, 1).toUpperCase() }}
          </span>
          <span class="min-w-0 flex-1">
            <span class="flex items-center gap-1">
              <span class="block min-w-0 truncate text-[13px] leading-4" :title="project.name">
                {{ project.name }}
              </span>
              <span
                v-if="project.info?.development"
                class="shrink-0 rounded bg-amber-500/15 px-1 text-[9px] font-semibold leading-3 text-amber-600 dark:text-amber-400"
                :title="t('list.devPreview')"
                >DEV</span
              >
            </span>
            <span class="block truncate font-mono text-[10px] leading-3 text-muted-foreground">
              {{ project.id || project.root }}
            </span>
          </span>
          <PhWarningCircle
            v-if="project.error"
            class="size-3.5 shrink-0 text-destructive"
            :title="project.error"
          />
          <DropdownMenu>
            <DropdownMenuTrigger as-child>
              <Button
                variant="ghost"
                size="icon-xs"
                class="shrink-0 opacity-0 group-hover:opacity-100 data-[state=open]:opacity-100"
                :aria-label="t('list.more')"
                :disabled="busy"
                @click.stop
              >
                <PhDotsThree class="size-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" class="min-w-44 border border-border" @click.stop>
              <DropdownMenuItem :disabled="busy" @select="$emit('reveal', project)">
                <PhArrowSquareOut class="size-4 text-muted-foreground!" />{{ t("list.reveal") }}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                variant="destructive"
                :disabled="busy"
                @select="$emit('remove', project)"
              >
                <PhTrash class="size-4" />{{ t("list.remove") }}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>
    </ScrollArea>
  </aside>
</template>
