<script setup lang="ts">
import { computed, ref } from "vue";
import { PhPlus as Plus, PhTrash as Trash2 } from "@phosphor-icons/vue";
import {
  Button,
  Input,
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from "@sol/ui";
import type {
  JsonObject,
  JsonValue,
  SettingsField,
  SettingsForm,
  SettingsSelectOption,
  SettingsSnapshot,
} from "@sol/core";
import PluginSecretField from "@/components/PluginSecretField.vue";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";
import {
  fieldLabel,
  newListItem,
  resolveSettingsText,
  secretFields,
  spanClass,
} from "@/lib/plugin-settings-form";

const props = defineProps<{
  form: SettingsForm;
  modelValue: JsonObject;
  pluginId?: string;
  path?: string;
}>();
const emit = defineEmits<{
  "update:modelValue": [value: JsonObject];
  "secret-change": [snapshot: SettingsSnapshot<JsonObject>];
}>();

const { t, language } = useI18n();
const removing = ref("");
const error = ref("");
const fields = computed(() => (props.form?.fields ?? []).filter((field) => !field.hidden));
const languages = computed(() => props.form?.languages);

function label(field: SettingsField): string {
  return fieldLabel(field, language.value, languages.value, t);
}
function description(field: SettingsField): string | undefined {
  return resolveSettingsText(field.description, language.value, languages.value, t);
}
function optionLabel(option: SettingsSelectOption): string {
  return resolveSettingsText(option.label, language.value, languages.value, t) ?? option.value;
}

function isObject(value: JsonValue | undefined): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
function pathOf(field: SettingsField): string {
  return props.path ? `${props.path}.${field.key}` : field.key;
}
function controlId(field: SettingsField): string {
  return `setting-${pathOf(field).replace(/\./g, "-")}`;
}
function fieldValue(field: SettingsField): JsonValue | undefined {
  return props.modelValue[field.key];
}
function set(field: SettingsField, value: JsonValue): void {
  emit("update:modelValue", { ...props.modelValue, [field.key]: value });
}
function objectValue(field: SettingsField): JsonObject {
  const value = fieldValue(field);
  return isObject(value) ? value : {};
}
function listItems(field: SettingsField): JsonValue[] {
  const value = fieldValue(field);
  return Array.isArray(value) ? value : [];
}
function listItem(field: SettingsField, index: number): JsonObject {
  const value = listItems(field)[index];
  return isObject(value) ? value : {};
}
function itemId(field: SettingsField, index: number): string {
  const id = listItem(field, index)["id"];
  return typeof id === "string" ? id : "";
}
function itemPath(field: SettingsField, index: number): string {
  const id = itemId(field, index);
  return id ? `${pathOf(field)}.${id}` : pathOf(field);
}
function itemTitle(field: SettingsField, index: number): string {
  const name = listItem(field, index)["name"];
  if (typeof name === "string" && name.trim()) return name.trim();
  return resolveSettingsText(field.item?.title, language.value, languages.value, t) ?? label(field);
}
function setItem(field: SettingsField, index: number, value: JsonObject): void {
  set(
    field,
    listItems(field).map((current, position) => (position === index ? value : current)),
  );
}
function addItem(field: SettingsField): void {
  set(field, [...listItems(field), newListItem(field.item?.fields ?? [])]);
}
async function removeItem(field: SettingsField, index: number): Promise<void> {
  const base = pathOf(field);
  const id = itemId(field, index);
  const remove = () =>
    set(
      field,
      listItems(field).filter((_, position) => position !== index),
    );
  if (!props.pluginId || !id || removing.value) {
    remove();
    return;
  }
  removing.value = `${base}.${id}`;
  error.value = "";
  let snapshot: SettingsSnapshot<JsonObject> | undefined;
  try {
    for (const secret of secretFields(field.item?.fields ?? [], `${base}.${id}`)) {
      snapshot = await host.pluginSecretRemove(props.pluginId, secret);
    }
    if (snapshot) emit("secret-change", snapshot);
    remove();
  } catch (cause) {
    error.value = asHostError(cause).message;
  } finally {
    removing.value = "";
  }
}
function setValue(field: SettingsField, value: string | number): void {
  set(field, field.type === "input" ? String(value) : Number(value));
}
function textValue(field: SettingsField): string {
  const value = fieldValue(field);
  return value === null || value === undefined ? "" : String(value);
}
function selectValue(field: SettingsField): string {
  return String(fieldValue(field) ?? "");
}
function addLabel(field: SettingsField): string {
  return (
    resolveSettingsText(field.addLabel, language.value, languages.value, t) ??
    t("plugins.detail.addItem")
  );
}
function itemLimit(field: SettingsField): number {
  return field.maxItems ?? 32;
}
</script>

<template>
  <div class="@container min-w-0">
    <div class="grid grid-cols-12 gap-x-4 gap-y-4">
      <template v-for="field in fields" :key="field.key">
        <div
          v-if="field.type === 'object' && !field.hidden"
          :class="spanClass(field.span)"
          class="space-y-3 rounded-lg border border-border p-3"
        >
          <div class="space-y-1">
            <span class="text-sm leading-5 font-medium">{{ label(field) }}</span>
            <p v-if="description(field)" class="text-xs leading-5 text-muted-foreground">
              {{ description(field) }}
            </p>
          </div>
          <PluginSettingsForm
            :form="{ fields: field.fields ?? [], languages: form.languages }"
            :model-value="objectValue(field)"
            :plugin-id="pluginId"
            :path="pathOf(field)"
            @update:model-value="set(field, $event)"
            @secret-change="emit('secret-change', $event)"
          />
        </div>

        <div v-else-if="field.type === 'list'" :class="spanClass(field.span)" class="space-y-3">
          <div class="space-y-1">
            <div class="flex items-center justify-between gap-3">
              <Label class="text-sm leading-5 font-medium">{{ label(field) }}</Label>
              <span class="text-[11px] text-muted-foreground">{{
                t("plugins.detail.itemCount", { count: listItems(field).length })
              }}</span>
            </div>
            <p v-if="description(field)" class="text-xs leading-5 text-muted-foreground">
              {{ description(field) }}
            </p>
          </div>
          <p v-if="listItems(field).length === 0" class="text-xs leading-5 text-muted-foreground">
            {{ t("plugins.detail.emptyArray") }}
          </p>
          <div
            v-for="(_, index) in listItems(field)"
            :key="itemId(field, index) || index"
            class="space-y-2 rounded-lg border border-border p-3"
          >
            <div class="flex items-center gap-2 border-b border-border pb-2">
              <span class="min-w-0 flex-1 truncate text-sm font-medium">{{
                itemTitle(field, index)
              }}</span>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                :aria-label="t('plugins.detail.removeItem')"
                :title="t('plugins.detail.removeItem')"
                :disabled="!!itemId(field, index) && removing === itemPath(field, index)"
                @click="removeItem(field, index)"
              >
                <Trash2 class="size-3.5 text-muted-foreground" aria-hidden="true" />
              </Button>
            </div>
            <PluginSettingsForm
              :form="{ fields: field.item?.fields ?? [], languages: form.languages }"
              :model-value="listItem(field, index)"
              :plugin-id="pluginId"
              :path="itemPath(field, index)"
              @update:model-value="setItem(field, index, $event)"
              @secret-change="emit('secret-change', $event)"
            />
          </div>
          <p v-if="error" role="alert" class="text-xs leading-5 text-destructive">{{ error }}</p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            :disabled="listItems(field).length >= itemLimit(field)"
            @click="addItem(field)"
          >
            <Plus class="size-3.5" aria-hidden="true" />{{ addLabel(field) }}
          </Button>
        </div>

        <div
          v-else-if="field.type === 'boolean'"
          :class="spanClass(field.span)"
          class="flex items-start justify-between gap-4 py-1"
        >
          <div class="min-w-0 space-y-1">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <p v-if="description(field)" class="text-xs leading-5 text-muted-foreground">
              {{ description(field) }}
            </p>
          </div>
          <Switch
            :id="controlId(field)"
            :model-value="fieldValue(field) === true"
            @update:model-value="set(field, $event)"
          />
        </div>

        <div v-else-if="field.type === 'password'" :class="spanClass(field.span)" class="space-y-1">
          <div class="space-y-1">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <p v-if="description(field)" class="text-xs leading-5 text-muted-foreground">
              {{ description(field) }}
            </p>
          </div>
          <PluginSecretField
            v-if="pluginId"
            :input-id="controlId(field)"
            :required="field.required === true"
            :plugin-id="pluginId"
            :field="pathOf(field)"
            :label="label(field)"
            @change="emit('secret-change', $event)"
          />
        </div>

        <div v-else-if="field.type === 'select'" :class="spanClass(field.span)" class="space-y-1">
          <div class="space-y-1">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <p v-if="description(field)" class="text-xs leading-5 text-muted-foreground">
              {{ description(field) }}
            </p>
          </div>
          <Select
            :model-value="selectValue(field)"
            @update:model-value="set(field, String($event ?? ''))"
          >
            <SelectTrigger :id="controlId(field)" class="w-full">
              <SelectValue :placeholder="t('plugins.selectPlaceholder')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem
                v-for="option in field.options ?? []"
                :key="option.value"
                :value="option.value"
                >{{ optionLabel(option) }}</SelectItem
              >
            </SelectContent>
          </Select>
        </div>

        <div v-else :class="spanClass(field.span)" class="space-y-1">
          <div class="space-y-1">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <p v-if="description(field)" class="text-xs leading-5 text-muted-foreground">
              {{ description(field) }}
            </p>
          </div>
          <Input
            :id="controlId(field)"
            class="w-full"
            :type="field.type === 'input' ? 'text' : 'number'"
            :min="field.min"
            :max="field.max"
            :step="field.type === 'integer' ? 1 : field.step"
            :maxlength="field.maxLength"
            :aria-required="field.required || undefined"
            :model-value="textValue(field)"
            @update:model-value="setValue(field, $event)"
          />
        </div>
      </template>
    </div>
  </div>
</template>
