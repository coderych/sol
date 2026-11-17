<script setup lang="ts">
import { ref } from "vue";
import { sol } from "@sol/sdk";
import { Button, Input, ScrollArea } from "@sol/ui";
const prefix = ref("");
const revision = ref(0);
const error = ref("");
const loading = ref(true);
async function initialize(): Promise<void> {
  try {
    const snapshot = await sol.settings.get<{ prefix: string }>();
    prefix.value = snapshot.values.prefix;
    revision.value = snapshot.revision;
  } catch (cause) {
    error.value = String(cause);
  } finally {
    loading.value = false;
  }
  await sol.commands.ready();
}
async function save(): Promise<void> {
  try {
    const snapshot = await sol.settings.set(
      { prefix: prefix.value },
      { expectedRevision: revision.value },
    );
    revision.value = snapshot.revision;
  } catch (cause) {
    error.value = String(cause);
  }
}
void initialize();
</script>
<template>
  <ScrollArea class="h-full"
    ><div class="space-y-4 p-4">
      <h1 class="text-lg font-semibold">复制前缀</h1>
      <Input v-model="prefix" :disabled="loading" /><Button :disabled="loading" @click="save"
        >保存</Button
      >
      <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
    </div></ScrollArea
  >
</template>
