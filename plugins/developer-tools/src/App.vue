<script setup lang="ts">
import { sol, type InvocationContext } from "@sol/sdk";
import { TooltipProvider } from "@sol/ui";
import { onBeforeUnmount, ref } from "vue";
import { setLocale, t } from "./lib/i18n";
import DevelopPage from "./components/develop/DevelopPage.vue";
import ConfirmDialog from "./components/common/ConfirmDialog.vue";
import Toaster from "./components/common/Toaster.vue";

const context = ref<InvocationContext | null>(null);
let initialized = false;
const unlistenEnter = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  if (!initialized) {
    initialized = true;
    setLocale(ctx.locale);
  }
});
const unlistenLocale = sol.host.onLocaleChange((value) => setLocale(value));
onBeforeUnmount(() => {
  unlistenEnter();
  unlistenLocale();
});
void sol.commands.ready();
</script>

<template>
  <TooltipProvider>
    <DevelopPage v-if="context" :context="context" />
    <div v-else class="flex h-full items-center justify-center text-sm text-muted-foreground">
      {{ t("error.notReady") }}
    </div>
    <ConfirmDialog />
    <Toaster />
  </TooltipProvider>
</template>
