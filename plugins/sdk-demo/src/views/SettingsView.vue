<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { sol, type JsonObject } from "@sol/sdk";
import { Button, Input } from "@sol/ui";

const loading = ref(true);
const saving = ref(false);
const revision = ref(0);
const values = ref<JsonObject>({});
const greeting = ref("");
const status = ref("");
let unsubscribe: (() => void) | null = null;

function applySnapshot(snapshot: { revision: number; values: JsonObject }) {
  revision.value = snapshot.revision;
  values.value = { ...snapshot.values };
  greeting.value = typeof snapshot.values.greeting === "string" ? snapshot.values.greeting : "";
}

async function refresh() {
  loading.value = true;
  status.value = "";
  try {
    const snapshot = await sol.settings.get();
    applySnapshot(snapshot);
  } catch (cause) {
    status.value = `读取设置失败：${cause instanceof Error ? cause.message : String(cause)}`;
  } finally {
    loading.value = false;
  }
}

async function save() {
  if (saving.value) return;
  saving.value = true;
  status.value = "";
  try {
    const next = await sol.settings.set(
      { ...values.value, greeting: greeting.value },
      { expectedRevision: revision.value },
    );
    applySnapshot(next);
    status.value = `已保存（revision ${next.revision}）`;
  } catch (cause) {
    status.value = `保存失败：${cause instanceof Error ? cause.message : String(cause)}`;
  } finally {
    saving.value = false;
  }
}

async function resetAll() {
  if (saving.value) return;
  saving.value = true;
  status.value = "";
  try {
    const next = await sol.settings.reset({ expectedRevision: revision.value });
    applySnapshot(next);
    status.value = `已重置为默认值（revision ${next.revision}）`;
  } catch (cause) {
    status.value = `重置失败：${cause instanceof Error ? cause.message : String(cause)}`;
  } finally {
    saving.value = false;
  }
}

onMounted(() => {
  unsubscribe = sol.settings.onChange((snapshot) => applySnapshot(snapshot));
  void sol.commands.ready();
  void refresh();
});

onBeforeUnmount(() => {
  unsubscribe?.();
});
</script>

<template>
  <div class="flex h-full min-h-0 flex-col gap-4 overflow-auto bg-background p-4 text-foreground">
    <header class="space-y-1">
      <h1 class="text-sm font-semibold">SDK 演示自定义设置页</h1>
      <p class="text-xs text-muted-foreground">
        独立 <code class="font-mono">settingsEntry</code> 页面，演示通过
        <code class="font-mono">sol.settings.*</code> 读写与同步插件配置。
      </p>
    </header>

    <div class="rounded-lg border border-border bg-card p-3 space-y-3">
      <div class="space-y-1.5">
        <label class="text-xs font-medium" for="sdk-demo-greeting">默认问候语 (greeting)</label>
        <div class="flex items-center gap-2">
          <Input
            id="sdk-demo-greeting"
            v-model="greeting"
            class="h-8 flex-1 text-xs"
            placeholder="输入问候语"
            :disabled="loading || saving"
          />
          <Button size="sm" :disabled="loading || saving" @click="save">保存</Button>
          <Button size="sm" variant="outline" :disabled="loading || saving" @click="resetAll">
            重置
          </Button>
        </div>
      </div>

      <p v-if="status" class="text-xs text-muted-foreground">{{ status }}</p>
    </div>

    <div class="rounded-lg border border-border bg-card p-3 space-y-1.5">
      <div class="flex items-center justify-between text-xs">
        <span class="font-medium">当前快照（revision {{ revision }}）</span>
        <Button size="xs" variant="ghost" :disabled="loading" @click="refresh">刷新</Button>
      </div>
      <pre
        class="max-h-72 overflow-auto rounded bg-muted/60 p-2.5 font-mono text-[11px] leading-relaxed"
        >{{ JSON.stringify(values, null, 2) }}</pre>
    </div>
  </div>
</template>
