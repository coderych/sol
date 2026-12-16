<script setup lang="ts">
import { ref } from "vue";
import { Button } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { output, error, busy, lastAction, events, clearEvents } = useLabRuntime();
const tab = ref<"output" | "events">("output");
</script>

<template>
  <section class="shrink-0 border-t border-border bg-muted/20 px-4 py-2.5">
    <div class="mb-1.5 flex items-center justify-between gap-2">
      <div class="flex items-center gap-2">
        <button
          type="button"
          class="rounded px-2 py-0.5 text-xs font-medium"
          :class="
            tab === 'output'
              ? 'bg-accent text-accent-foreground'
              : 'text-muted-foreground hover:bg-muted'
          "
          @click="tab = 'output'"
        >
          执行结果
        </button>
        <button
          type="button"
          class="rounded px-2 py-0.5 text-xs font-medium"
          :class="
            tab === 'events'
              ? 'bg-accent text-accent-foreground'
              : 'text-muted-foreground hover:bg-muted'
          "
          @click="tab = 'events'"
        >
          实时事件 ({{ events.length }})
        </button>
        <span v-if="lastAction" class="text-xs text-muted-foreground">
          最近：{{ lastAction }}
        </span>
        <span v-if="busy" class="font-mono text-xs text-primary">执行中: {{ busy }}</span>
      </div>
      <Button
        v-if="tab === 'events' && events.length"
        variant="ghost"
        size="sm"
        @click="clearEvents"
      >
        清空事件
      </Button>
    </div>

    <div
      v-if="tab === 'output'"
      class="max-h-36 overflow-auto rounded-md border border-border bg-background p-2"
    >
      <p v-if="error" class="mb-1 font-mono text-xs text-destructive">{{ error }}</p>
      <pre class="whitespace-pre-wrap break-all font-mono text-xs text-foreground">{{
        output
      }}</pre>
    </div>

    <div
      v-else
      class="max-h-36 overflow-auto rounded-md border border-border bg-background p-2 font-mono text-xs"
    >
      <p v-if="!events.length" class="text-muted-foreground">暂无事件记录</p>
      <div v-for="(item, index) in events" :key="index" class="py-0.5 text-foreground">
        {{ item }}
      </div>
    </div>
  </section>
</template>
