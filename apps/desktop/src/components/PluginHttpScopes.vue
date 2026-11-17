<script setup lang="ts">
import type { PluginHttpScope } from "@sol/core";
import { useI18n } from "@/composables/use-i18n";
defineProps<{ scopes: PluginHttpScope[] }>();
const { t } = useI18n();
</script>

<template>
  <div class="space-y-1 text-xs text-muted-foreground">
    <p>{{ t("plugins.httpScope") }}</p>
    <ul class="space-y-2">
      <li v-for="(scope, index) in scopes" :key="index" class="break-all">
        <p>{{ scope.origin ?? t("plugins.httpUnset") }}</p>
        <p>{{ scope.paths.join("、") }}</p>
      </li>
    </ul>
  </div>
</template>
