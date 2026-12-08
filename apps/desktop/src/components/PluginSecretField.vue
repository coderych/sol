<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import { Input } from "@sol/ui";
import type { JsonObject, SettingsSnapshot } from "@sol/core";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";

const props = defineProps<{
  pluginId: string;
  field: string;
  label: string;
  inputId?: string;
  required?: boolean;
}>();
const { t } = useI18n();
const emit = defineEmits<{ change: [snapshot: SettingsSnapshot<JsonObject>] }>();
const value = ref("");
const configured = ref<boolean | null>(null);
const busy = ref(false);
const dirty = ref(false);
const error = ref("");
let timer: ReturnType<typeof setTimeout> | undefined;
let sequence = 0;
watch(
  () => [props.pluginId, props.field],
  async () => {
    const current = ++sequence;
    clearTimeout(timer);
    value.value = "";
    configured.value = null;
    dirty.value = false;
    busy.value = false;
    error.value = "";
    try {
      const result = await host.pluginSecretHas(props.pluginId, props.field);
      if (current === sequence) configured.value = result;
    } catch (cause) {
      if (current === sequence) {
        configured.value = false;
        error.value = asHostError(cause).message;
      }
    }
  },
  { immediate: true },
);

onBeforeUnmount(() => {
  clearTimeout(timer);
  if (dirty.value && !error.value) void save();
});

function schedule(): void {
  clearTimeout(timer);
  timer = setTimeout(() => void save(), 300);
}

function update(next: string | number): void {
  value.value = String(next);
  dirty.value = true;
  error.value = "";
  schedule();
}

function clearStored(): void {
  if (configured.value && !value.value) update("");
}

async function save(): Promise<void> {
  clearTimeout(timer);
  if (busy.value || !dirty.value) return;
  const current = sequence;
  busy.value = true;
  dirty.value = false;
  error.value = "";
  const secret = value.value;
  try {
    const snapshot = secret
      ? await host.pluginSecretSave(props.pluginId, props.field, secret)
      : await host.pluginSecretRemove(props.pluginId, props.field);
    if (current !== sequence) return;
    configured.value = !!secret;
    emit("change", snapshot);
  } catch (cause) {
    if (current !== sequence) return;
    dirty.value = true;
    error.value = asHostError(cause).message;
  } finally {
    if (current === sequence) {
      busy.value = false;
      if (dirty.value && !error.value) schedule();
    }
  }
}
</script>

<template>
  <div class="space-y-2">
    <Input
      :id="inputId"
      :model-value="value"
      type="password"
      class="h-8"
      autocomplete="new-password"
      :aria-label="label"
      :aria-required="required || undefined"
      :aria-invalid="!!error || undefined"
      :placeholder="configured ? '••••••••' : t('plugins.fieldPlaceholder', { title: label })"
      :disabled="configured === null"
      @update:model-value="update"
      @blur="save"
      @keydown.enter.prevent="save"
      @keydown.delete="clearStored"
      @keydown.backspace="clearStored"
    />
    <p v-if="error" role="alert" class="text-xs leading-5 text-destructive">{{ error }}</p>
  </div>
</template>
