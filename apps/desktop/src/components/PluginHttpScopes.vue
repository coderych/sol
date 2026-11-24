<script setup lang="ts">
import type { PluginHttpScope } from "@sol/core";
import { useI18n } from "@/composables/use-i18n";
defineProps<{ scopes: PluginHttpScope[] }>();
const { t } = useI18n();
</script>

<template>
  <div class="space-y-2 text-xs">
    <p class="font-medium text-muted-foreground">{{ t("plugins.httpScope") }}</p>
    <ul class="space-y-2">
      <li v-for="(scope, index) in scopes" :key="index" class="space-y-1.5">
        <p class="break-all font-mono text-[11px]">{{ scope.origin ?? t("plugins.httpUnset") }}</p>
        <div class="flex flex-wrap gap-1.5">
          <span
            v-for="path in scope.paths"
            :key="path"
            class="rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-[11px] text-muted-foreground"
            >{{ path }}</span
          >
        </div>
      </li>
    </ul>
  </div>
</template>
