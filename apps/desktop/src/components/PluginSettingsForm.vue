<script setup lang="ts">
import { computed, ref } from "vue";
import { PhInfo, PhPlus as Plus, PhTrash as Trash2 } from "@phosphor-icons/vue";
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
  Tooltip,
  TooltipContent,
  TooltipTrigger,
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
  if (removing.value) return;
  const base = pathOf(field);
  const id = itemId(field, index);
  const remove = () =>
    set(
      field,
      listItems(field).filter((_, position) => position !== index),
    );
  if (!props.pluginId || !id) {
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
function parseNumberInput(field: SettingsField, value: string | number): number | null {
  const text = typeof value === "number" ? String(value) : value.trim();
  if (!text) return null;
  const parsed = Number(text);
  if (!Number.isFinite(parsed)) return null;
  if (field.type === "integer" && !Number.isInteger(parsed)) return null;
  return parsed;
}
function setValue(field: SettingsField, value: string | number): void {
  if (field.type === "input") {
    set(field, String(value));
    return;
  }
  const parsed = parseNumberInput(field, value);
  if (parsed !== null) set(field, parsed);
}
function setListNumberOrTextField(
  field: SettingsField,
  index: number,
  sub: SettingsField,
  value: string | number,
): void {
  if (sub.type === "input") {
    setListItemField(field, index, sub, String(value));
    return;
  }
  const parsed = parseNumberInput(sub, value);
  if (parsed !== null) setListItemField(field, index, sub, parsed);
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
function itemVisibleFields(field: SettingsField): SettingsField[] {
  return (field.item?.fields ?? []).filter((sub) => !sub.hidden);
}
function isCompactList(field: SettingsField): boolean {
  const subFields = itemVisibleFields(field);
  if (subFields.length === 0 || subFields.length > 3) return false;
  return subFields.every(
    (sub) => sub.type !== "object" && sub.type !== "list" && !description(sub),
  );
}
function compactGridStyle(subFields: SettingsField[]): Record<string, string> {
  if (
    subFields.length === 2 &&
    subFields[0]!.type === "input" &&
    subFields[1]!.type === "input" &&
    (subFields[0]!.key === "name" || (subFields[0]!.maxLength ?? 999) <= 60)
  ) {
    return { "--list-cols": "minmax(0, 1fr) minmax(0, 2fr) 2rem" };
  }
  const cols: string[] = subFields.map((sub) =>
    sub.type === "boolean" ? "auto" : "minmax(0, 1fr)",
  );
  cols.push("2rem");
  return { "--list-cols": cols.join(" ") };
}
function listItemFieldValue(
  field: SettingsField,
  index: number,
  sub: SettingsField,
): JsonValue | undefined {
  return listItem(field, index)[sub.key];
}
function setListItemField(
  field: SettingsField,
  index: number,
  sub: SettingsField,
  value: JsonValue,
): void {
  setItem(field, index, { ...listItem(field, index), [sub.key]: value });
}
function listItemTextValue(field: SettingsField, index: number, sub: SettingsField): string {
  const value = listItemFieldValue(field, index, sub);
  return value === null || value === undefined ? "" : String(value);
}
function isInline(field: SettingsField): boolean {
  if (field.layout === "inline") return true;
  if (field.layout === "vertical") return false;
  return !field.span || field.span === 12;
}
function inlineControlClass(field: SettingsField): string {
  if (!isInline(field)) return "w-full";
  if (field.type === "number" || field.type === "integer") return "w-28 max-w-[50%] shrink-0";
  if (field.type === "select") return "w-44 max-w-[60%] shrink-0";
  return "w-64 max-w-[60%] shrink-0";
}
function listItemControlId(field: SettingsField, index: number, sub: SettingsField): string {
  return `setting-${`${itemPath(field, index)}.${sub.key}`.replace(/\./g, "-")}`;
}
</script>

<template>
  <div class="@container min-w-0">
    <div class="grid grid-cols-12 gap-x-4 gap-y-2.5">
      <template v-for="field in fields" :key="field.key">
        <div
          v-if="field.type === 'object' && !field.hidden"
          :class="spanClass(field.span)"
          class="space-y-3 rounded-lg border border-border p-3"
        >
          <div class="flex items-center gap-1.5">
            <span class="text-sm leading-5 font-medium">{{ label(field) }}</span>
            <Tooltip v-if="description(field)">
              <TooltipTrigger as-child>
                <span
                  tabindex="0"
                  class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                  :aria-label="description(field)"
                >
                  <PhInfo class="size-3.5" aria-hidden="true" />
                  <span class="sr-only">{{ description(field) }}</span>
                </span>
              </TooltipTrigger>
              <TooltipContent
                side="top"
                align="start"
                :collision-padding="12"
                class="max-w-64 leading-relaxed"
              >
                {{ description(field) }}
              </TooltipContent>
            </Tooltip>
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

        <div v-else-if="field.type === 'list'" :class="spanClass(field.span)" class="space-y-2.5">
          <div class="flex items-center justify-between gap-3">
            <div class="flex min-w-0 items-center gap-2">
              <Label class="text-sm leading-5 font-medium">{{ label(field) }}</Label>
              <Tooltip v-if="description(field)">
                <TooltipTrigger as-child>
                  <span
                    tabindex="0"
                    class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                    :aria-label="description(field)"
                  >
                    <PhInfo class="size-3.5" aria-hidden="true" />
                    <span class="sr-only">{{ description(field) }}</span>
                  </span>
                </TooltipTrigger>
                <TooltipContent
                  side="top"
                  align="start"
                  :collision-padding="12"
                  class="max-w-64 leading-relaxed"
                >
                  {{ description(field) }}
                </TooltipContent>
              </Tooltip>
              <span class="text-xs tabular-nums text-muted-foreground">{{
                t("plugins.detail.itemCount", { count: listItems(field).length })
              }}</span>
            </div>
            <Button
              type="button"
              variant="outline"
              size="xs"
              :disabled="listItems(field).length >= itemLimit(field)"
              @click="addItem(field)"
            >
              <Plus class="size-3.5" aria-hidden="true" />{{ addLabel(field) }}
            </Button>
          </div>

          <p
            v-if="listItems(field).length === 0"
            class="border-t border-border py-3 text-xs leading-5 text-muted-foreground"
          >
            {{ t("plugins.detail.emptyArray") }}
          </p>

          <div v-else-if="isCompactList(field)" class="border-t border-border">
            <div
              class="hidden items-center gap-2 border-b border-border py-2 text-xs font-medium text-muted-foreground @min-[360px]:grid @min-[360px]:[grid-template-columns:var(--list-cols)]"
              :style="compactGridStyle(itemVisibleFields(field))"
            >
              <span v-for="sub in itemVisibleFields(field)" :key="sub.key" class="truncate">{{
                label(sub)
              }}</span>
              <span aria-hidden="true" />
            </div>
            <div class="divide-y divide-border">
              <div
                v-for="(_, index) in listItems(field)"
                :key="itemId(field, index) || index"
                data-list-item
                class="grid grid-cols-1 items-center gap-2 py-2 @min-[360px]:[grid-template-columns:var(--list-cols)]"
                :style="compactGridStyle(itemVisibleFields(field))"
              >
                <span class="sr-only">{{ itemTitle(field, index) }}</span>
                <div v-for="sub in itemVisibleFields(field)" :key="sub.key" class="min-w-0">
                  <Switch
                    v-if="sub.type === 'boolean'"
                    :id="listItemControlId(field, index, sub)"
                    :aria-label="label(sub)"
                    :model-value="listItemFieldValue(field, index, sub) === true"
                    @update:model-value="setListItemField(field, index, sub, $event)"
                  />
                  <PluginSecretField
                    v-else-if="sub.type === 'password' && pluginId"
                    :input-id="listItemControlId(field, index, sub)"
                    :required="sub.required === true"
                    :plugin-id="pluginId"
                    :field="`${itemPath(field, index)}.${sub.key}`"
                    :label="label(sub)"
                    @change="emit('secret-change', $event)"
                  />
                  <Select
                    v-else-if="sub.type === 'select'"
                    :model-value="listItemTextValue(field, index, sub)"
                    @update:model-value="setListItemField(field, index, sub, String($event ?? ''))"
                  >
                    <SelectTrigger
                      :id="listItemControlId(field, index, sub)"
                      :aria-label="label(sub)"
                      class="h-8 w-full"
                    >
                      <SelectValue :placeholder="t('plugins.selectPlaceholder')" />
                    </SelectTrigger>
                    <SelectContent>
                      <SelectItem
                        v-for="option in sub.options ?? []"
                        :key="option.value"
                        :value="option.value"
                        >{{ optionLabel(option) }}</SelectItem
                      >
                    </SelectContent>
                  </Select>
                  <Input
                    v-else
                    :id="listItemControlId(field, index, sub)"
                    class="h-8 w-full"
                    :type="sub.type === 'input' ? 'text' : 'number'"
                    :min="sub.min"
                    :max="sub.max"
                    :step="sub.type === 'integer' ? 1 : sub.step"
                    :maxlength="sub.maxLength"
                    :aria-label="label(sub)"
                    :aria-required="sub.required || undefined"
                    :placeholder="label(sub)"
                    :model-value="listItemTextValue(field, index, sub)"
                    @update:model-value="setListNumberOrTextField(field, index, sub, $event)"
                  />
                </div>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  class="justify-self-end text-muted-foreground hover:text-foreground"
                  :aria-label="t('plugins.detail.removeItem')"
                  :title="t('plugins.detail.removeItem')"
                  :disabled="!!itemId(field, index) && removing === itemPath(field, index)"
                  @click="removeItem(field, index)"
                >
                  <Trash2 class="size-3.5" aria-hidden="true" />
                </Button>
              </div>
            </div>
          </div>

          <div v-else class="divide-y divide-border border-t border-border">
            <div
              v-for="(_, index) in listItems(field)"
              :key="itemId(field, index) || index"
              data-list-item
              class="space-y-2.5 py-3 first:pt-2.5 last:pb-0"
            >
              <div class="flex items-center justify-between gap-2">
                <span class="min-w-0 flex-1 truncate text-sm font-medium">{{
                  itemTitle(field, index)
                }}</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  class="text-muted-foreground hover:text-foreground"
                  :aria-label="t('plugins.detail.removeItem')"
                  :title="t('plugins.detail.removeItem')"
                  :disabled="!!itemId(field, index) && removing === itemPath(field, index)"
                  @click="removeItem(field, index)"
                >
                  <Trash2 class="size-3.5" aria-hidden="true" />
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
          </div>
          <p v-if="error" role="alert" class="text-xs leading-5 text-destructive">{{ error }}</p>
        </div>

        <div
          v-else-if="field.type === 'boolean'"
          :class="spanClass(field.span)"
          class="flex min-h-7 items-center justify-between gap-4"
        >
          <div class="flex min-w-0 items-center gap-1.5">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <Tooltip v-if="description(field)">
              <TooltipTrigger as-child>
                <span
                  tabindex="0"
                  class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                  :aria-label="description(field)"
                >
                  <PhInfo class="size-3.5" aria-hidden="true" />
                  <span class="sr-only">{{ description(field) }}</span>
                </span>
              </TooltipTrigger>
              <TooltipContent
                side="top"
                align="start"
                :collision-padding="12"
                class="max-w-64 leading-relaxed"
              >
                {{ description(field) }}
              </TooltipContent>
            </Tooltip>
          </div>
          <Switch
            :id="controlId(field)"
            :model-value="fieldValue(field) === true"
            @update:model-value="set(field, $event)"
          />
        </div>

        <div
          v-else-if="field.type === 'password'"
          :class="[
            spanClass(field.span),
            isInline(field) ? 'flex items-center justify-between gap-4' : 'space-y-1.5',
          ]"
        >
          <div class="flex min-w-0 items-center gap-1.5">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <Tooltip v-if="description(field)">
              <TooltipTrigger as-child>
                <span
                  tabindex="0"
                  class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                  :aria-label="description(field)"
                >
                  <PhInfo class="size-3.5" aria-hidden="true" />
                  <span class="sr-only">{{ description(field) }}</span>
                </span>
              </TooltipTrigger>
              <TooltipContent
                side="top"
                align="start"
                :collision-padding="12"
                class="max-w-64 leading-relaxed"
              >
                {{ description(field) }}
              </TooltipContent>
            </Tooltip>
          </div>
          <PluginSecretField
            v-if="pluginId"
            :class="inlineControlClass(field)"
            :input-id="controlId(field)"
            :required="field.required === true"
            :plugin-id="pluginId"
            :field="pathOf(field)"
            :label="label(field)"
            @change="emit('secret-change', $event)"
          />
        </div>

        <div
          v-else-if="field.type === 'select'"
          :class="[
            spanClass(field.span),
            isInline(field) ? 'flex items-center justify-between gap-4' : 'space-y-1.5',
          ]"
        >
          <div class="flex min-w-0 items-center gap-1.5">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <Tooltip v-if="description(field)">
              <TooltipTrigger as-child>
                <span
                  tabindex="0"
                  class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                  :aria-label="description(field)"
                >
                  <PhInfo class="size-3.5" aria-hidden="true" />
                  <span class="sr-only">{{ description(field) }}</span>
                </span>
              </TooltipTrigger>
              <TooltipContent
                side="top"
                align="start"
                :collision-padding="12"
                class="max-w-64 leading-relaxed"
              >
                {{ description(field) }}
              </TooltipContent>
            </Tooltip>
          </div>
          <Select
            :model-value="selectValue(field)"
            @update:model-value="set(field, String($event ?? ''))"
          >
            <SelectTrigger :id="controlId(field)" :class="['h-8', inlineControlClass(field)]">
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

        <div
          v-else
          :class="[
            spanClass(field.span),
            isInline(field) ? 'flex items-center justify-between gap-4' : 'space-y-1.5',
          ]"
        >
          <div class="flex min-w-0 items-center gap-1.5">
            <Label :for="controlId(field)" class="text-sm leading-5 font-medium">{{
              label(field)
            }}</Label>
            <Tooltip v-if="description(field)">
              <TooltipTrigger as-child>
                <span
                  tabindex="0"
                  class="inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-transparent text-muted-foreground outline-none hover:text-foreground focus-visible:border-focus-border focus-visible:bg-focus-background"
                  :aria-label="description(field)"
                >
                  <PhInfo class="size-3.5" aria-hidden="true" />
                  <span class="sr-only">{{ description(field) }}</span>
                </span>
              </TooltipTrigger>
              <TooltipContent
                side="top"
                align="start"
                :collision-padding="12"
                class="max-w-64 leading-relaxed"
              >
                {{ description(field) }}
              </TooltipContent>
            </Tooltip>
          </div>
          <Input
            :id="controlId(field)"
            :class="['h-8', inlineControlClass(field)]"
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
