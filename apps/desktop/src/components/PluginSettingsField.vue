<script setup lang="ts">
import { computed, useId } from "vue";
import { PhPlus as Plus, PhTrash as Trash2 } from "@phosphor-icons/vue";
import {
  Button,
  Input,
  Label,
  Switch,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@sol/ui";
import type { JsonObject, JsonValue, SettingsSnapshot } from "@sol/core";
import PluginSecretField from "@/components/PluginSecretField.vue";
import { useI18n } from "@/composables/use-i18n";

const props = defineProps<{
  schema: JsonObject;
  // String must precede Boolean so Vue preserves empty text values.
  modelValue: string | number | boolean | null | JsonValue[] | JsonObject | undefined;
  label?: string;
  pluginId?: string;
  fieldId?: string;
  required?: boolean;
}>();
const controlId = useId();
const { t } = useI18n();
const grouped = computed(() => ["object", "array"].includes(String(props.schema.type)));
const secret = computed(
  () => props.schema.writeOnly === true && props.schema["x-sol-secret"] === true,
);
const emit = defineEmits<{
  "update:modelValue": [value: JsonValue];
  "secret-change": [snapshot: SettingsSnapshot<JsonObject>];
}>();
const properties = computed(() => Object.entries((props.schema.properties ?? {}) as JsonObject));
const items = computed(() => (Array.isArray(props.modelValue) ? props.modelValue : []));
function field(name: string, value: JsonValue): void {
  emit("update:modelValue", { ...(props.modelValue as JsonObject), [name]: value });
}
function item(index: number, value: JsonValue): void {
  emit(
    "update:modelValue",
    items.value.map((current, position) => (position === index ? value : current)),
  );
}
function addItem(): void {
  const schema = props.schema.items as JsonObject;
  const value =
    schema.type === "object"
      ? {}
      : schema.type === "array"
        ? []
        : schema.type === "boolean"
          ? false
          : ["number", "integer"].includes(String(schema.type))
            ? 0
            : "";
  emit("update:modelValue", [...items.value, value]);
}
</script>

<template>
  <div
    class="min-w-0"
    :class="
      grouped && label
        ? 'space-y-1'
        : grouped || !label
          ? 'space-y-3'
          : schema.type === 'boolean'
            ? 'grid grid-cols-[minmax(0,1fr)_auto] items-center gap-4'
            : 'grid items-center gap-3 @min-[420px]:grid-cols-[minmax(0,1fr)_minmax(0,11rem)]'
    "
    :role="grouped && label ? 'group' : undefined"
    :aria-labelledby="grouped && label ? `${controlId}-label` : undefined"
  >
    <div
      v-if="label || schema.description"
      class="space-y-1"
      :class="grouped && label ? 'border-b border-border pb-2' : ''"
    >
      <div class="flex items-center justify-between gap-3">
        <Label
          v-if="label"
          :id="`${controlId}-label`"
          class="text-sm leading-5 font-medium"
          :for="grouped ? undefined : controlId"
          >{{ schema.title ?? label
          }}<span v-if="required" class="ml-1 text-destructive" aria-hidden="true">*</span></Label
        >
        <span v-if="schema.type === 'array'" class="text-[11px] text-muted-foreground">{{
          t("plugins.detail.itemCount", { count: items.length })
        }}</span>
      </div>
      <p
        v-if="schema.description && !secret"
        :id="`${controlId}-hint`"
        class="text-xs leading-5 text-muted-foreground"
      >
        {{ schema.description }}
      </p>
    </div>
    <div
      class="min-w-0"
      :class="
        grouped && label ? '@container pl-3' : schema.type === 'boolean' ? 'flex justify-end' : ''
      "
    >
      <PluginSecretField
        v-if="secret && pluginId && fieldId"
        :input-id="controlId"
        :required="required"
        :plugin-id="pluginId"
        :field="fieldId"
        :label="String(schema.title ?? label ?? fieldId)"
        @change="emit('secret-change', $event)"
      />
      <div v-else-if="schema.type === 'object'">
        <PluginSettingsField
          v-for="[name, child] in properties"
          :key="name"
          :label="name"
          class="py-3"
          :required="Array.isArray(schema.required) && schema.required.includes(name)"
          :plugin-id="pluginId"
          :field-id="fieldId ? `${fieldId}.${name}` : name"
          :schema="child as JsonObject"
          :model-value="(modelValue as JsonObject)?.[name]"
          @update:model-value="field(name, $event)"
          @secret-change="emit('secret-change', $event)"
        />
      </div>
      <div v-else-if="schema.type === 'array'" class="space-y-3 py-3">
        <p v-if="items.length === 0" class="text-xs leading-5 text-muted-foreground">
          {{ t("plugins.detail.emptyArray") }}
        </p>
        <div v-for="(value, index) in items" :key="index" class="flex items-start gap-3 py-3">
          <PluginSettingsField
            class="min-w-0 flex-1"
            :label="t('plugins.detail.itemLabel', { index: index + 1 })"
            :schema="schema.items as JsonObject"
            :model-value="value"
            @update:model-value="item(index, $event)"
          />
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            :aria-label="t('plugins.detail.removeItem')"
            :title="t('plugins.detail.removeItem')"
            @click="
              emit(
                'update:modelValue',
                items.filter((_, position) => position !== index),
              )
            "
            ><Trash2 class="size-3.5 text-muted-foreground" aria-hidden="true"
          /></Button>
        </div>
        <Button type="button" variant="outline" size="sm" @click="addItem"
          ><Plus class="size-3.5" aria-hidden="true" />{{ t("plugins.detail.addItem") }}</Button
        >
      </div>
      <Switch
        v-else-if="schema.type === 'boolean'"
        :id="controlId"
        :aria-describedby="schema.description ? `${controlId}-hint` : undefined"
        :model-value="modelValue === true"
        @update:model-value="emit('update:modelValue', $event)"
      />
      <Select
        v-else-if="Array.isArray(schema.enum)"
        :model-value="String(modelValue ?? '')"
        @update:model-value="
          emit(
            'update:modelValue',
            schema.enum!.find((value: JsonValue) => String(value) === String($event)) ?? null,
          )
        "
      >
        <SelectTrigger
          :id="controlId"
          class="w-full"
          :aria-required="required || undefined"
          :aria-describedby="schema.description ? `${controlId}-hint` : undefined"
          ><SelectValue
        /></SelectTrigger>
        <SelectContent
          ><SelectItem v-for="value in schema.enum" :key="String(value)" :value="String(value)">{{
            value
          }}</SelectItem></SelectContent
        >
      </Select>
      <Input
        v-else
        :id="controlId"
        class="w-full"
        :aria-required="required || undefined"
        :aria-describedby="schema.description ? `${controlId}-hint` : undefined"
        :type="['integer', 'number'].includes(String(schema.type)) ? 'number' : 'text'"
        :min="typeof schema.minimum === 'number' ? schema.minimum : undefined"
        :max="typeof schema.maximum === 'number' ? schema.maximum : undefined"
        :step="schema.type === 'integer' ? 1 : schema.type === 'number' ? 'any' : undefined"
        :maxlength="typeof schema.maxLength === 'number' ? schema.maxLength : undefined"
        :model-value="String(modelValue ?? '')"
        @update:model-value="
          emit(
            'update:modelValue',
            ['integer', 'number'].includes(String(schema.type)) ? Number($event) : String($event),
          )
        "
      />
    </div>
  </div>
</template>
