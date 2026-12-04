<script setup lang="ts">
import { PhWrench } from "@phosphor-icons/vue";
import {
  sol,
  type InvocationContext,
  type PathItem,
  type PluginProjectOptions,
  type PluginProjectPatch,
} from "@sol/sdk";
import { onBeforeUnmount, computed, ref } from "vue";
import NewProjectForm from "./components/NewProjectForm.vue";
import ProjectDetail from "./components/ProjectDetail.vue";
import ProjectList from "./components/ProjectList.vue";
import { setLocale, t } from "./lib/i18n";
import {
  DEFAULT_DEV_URL,
  LAST_ROOT_KEY,
  PROJECTS_KEY,
  normalizeProjects,
  storedProjects,
  type ProjectRecord,
} from "./lib/projects";

const context = ref<InvocationContext | null>(null);
const projects = ref<ProjectRecord[]>([]);
const selectedRoot = ref<string | null>(null);
const creating = ref(false);
const busy = ref(false);
let initialized = false;
let unlistenEnter: (() => void) | undefined;
let unlistenLocale: (() => void) | undefined;
let previousRoot: string | null = null;

unlistenLocale = sol.host.onLocaleChange((value) => setLocale(value));
unlistenEnter = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  if (!initialized) {
    initialized = true;
    setLocale(ctx.locale);
    void initialize();
  }
});
onBeforeUnmount(() => {
  unlistenEnter?.();
  unlistenLocale?.();
});
void sol.commands.ready();

const selected = computed(
  () => projects.value.find((record) => record.root === selectedRoot.value) ?? null,
);

function message(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

/** 操作失败走通知，不把一次性提示堆在页面上；用户取消不算错误。 */
function fail(cause: unknown): void {
  if ((cause as { code?: string } | null)?.code === "CANCELLED") return;
  void sol.ui.toast({ message: message(cause), tone: "error" }).catch(() => undefined);
}

function options() {
  const ctx = context.value;
  if (!ctx) throw new Error(t("error.notReady"));
  return { invocationId: ctx.invocationId, signal: ctx.signal };
}

async function toast(text: string): Promise<void> {
  await sol.ui.toast({ message: text, tone: "success" }).catch(() => undefined);
}

async function persist(): Promise<void> {
  try {
    await sol.storage.set(PROJECTS_KEY, storedProjects(projects.value));
    await sol.storage.set(LAST_ROOT_KEY, selectedRoot.value);
  } catch (cause) {
    fail(cause);
  }
}

async function initialize(): Promise<void> {
  try {
    const [stored, lastRoot] = await Promise.all([
      sol.storage.get(PROJECTS_KEY),
      sol.storage.get(LAST_ROOT_KEY),
    ]);
    projects.value = normalizeProjects(stored);
    const preferred = typeof lastRoot === "string" ? lastRoot : null;
    selectedRoot.value = projects.value.some((record) => record.root === preferred)
      ? preferred
      : (projects.value[0]?.root ?? null);
    previousRoot = selectedRoot.value;
    await Promise.all(projects.value.map((record) => refreshRecord(record)));
    await persist();
  } catch (cause) {
    fail(cause);
  }
}

async function refreshRecord(record: ProjectRecord): Promise<void> {
  try {
    const info = await sol.developer.projectInfo(record.root, options());
    record.info = info;
    record.error = null;
    record.name = info.name;
    record.id = info.id;
    record.iconUrl = info.iconUrl;
  } catch (cause) {
    record.info = null;
    record.error = message(cause);
  }
}

async function pickDirectory(): Promise<PathItem | null> {
  return pickSelection({ mode: "directory", access: "read-write" });
}

async function pickFile(): Promise<PathItem | null> {
  return pickSelection({ mode: "file", access: "read" });
}

async function pickSelection(options: {
  mode: "file" | "directory";
  access: "read" | "read-write";
}): Promise<PathItem | null> {
  const ctx = context.value;
  if (!ctx) {
    fail(new Error(t("error.notReady")));
    return null;
  }
  try {
    const [item] = await sol.files.select(options, {
      invocationId: ctx.invocationId,
      signal: ctx.signal,
    });
    return item ?? null;
  } catch (cause) {
    fail(cause);
    return null;
  }
}

async function selectProject(root: string): Promise<void> {
  creating.value = false;
  selectedRoot.value = root;
  previousRoot = root;
  const record = projects.value.find((item) => item.root === root);
  if (record) await refreshRecord(record);
  await persist();
}

function newProject(): void {
  previousRoot = selectedRoot.value;
  creating.value = true;
  selectedRoot.value = null;
}

function cancelCreate(): void {
  creating.value = false;
  selectedRoot.value = previousRoot ?? projects.value[0]?.root ?? null;
}

async function openProject(): Promise<void> {
  creating.value = false;
  const selectedPath = await pickDirectory();
  if (!selectedPath) return;
  busy.value = true;
  try {
    const info = await sol.developer.projectInfo(selectedPath.displayPath, options());
    const existing = projects.value.find(
      (record) => record.root === info.root || record.root === selectedPath.displayPath,
    );
    if (existing) {
      existing.root = info.root;
      existing.info = info;
      existing.name = info.name;
      existing.id = info.id;
      existing.iconUrl = info.iconUrl;
      existing.error = null;
      selectedRoot.value = existing.root;
    } else {
      const record: ProjectRecord = {
        root: info.root,
        name: info.name,
        id: info.id,
        iconUrl: info.iconUrl,
        devUrl: DEFAULT_DEV_URL,
        addedAt: Date.now(),
        info,
        error: null,
      };
      projects.value = [record, ...projects.value];
      selectedRoot.value = record.root;
    }
    previousRoot = selectedRoot.value;
    await persist();
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function createProject(project: PluginProjectOptions): Promise<void> {
  busy.value = true;
  try {
    const info = await sol.developer.createProject(project, options());
    const existing = projects.value.find((record) => record.root === info.root);
    const record: ProjectRecord = existing ?? {
      root: info.root,
      name: info.name,
      id: info.id,
      iconUrl: info.iconUrl,
      devUrl: DEFAULT_DEV_URL,
      addedAt: Date.now(),
      info: null,
      error: null,
    };
    record.info = info;
    record.name = info.name;
    record.id = info.id;
    record.iconUrl = info.iconUrl;
    record.error = null;
    if (!existing) projects.value = [record, ...projects.value];
    creating.value = false;
    selectedRoot.value = record.root;
    previousRoot = record.root;
    await persist();
    await toast(t("toast.created"));
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function saveProject(patch: PluginProjectPatch): Promise<void> {
  const record = selected.value;
  if (!record) return;
  busy.value = true;
  try {
    const info = await sol.developer.updateProject(record.root, patch, options());
    record.info = info;
    record.name = info.name;
    record.id = info.id;
    record.iconUrl = info.iconUrl;
    record.error = null;
    await persist();
    if (info.development) {
      try {
        await sol.developer.reload(record.id, options());
        await refreshRecord(record);
      } catch (cause) {
        fail(cause);
        return;
      }
    }
    await toast(t("toast.saved"));
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function startPreview(origin: string | null): Promise<void> {
  const record = selected.value;
  if (!record) return;
  busy.value = true;
  try {
    await sol.developer.register(record.root, origin, options());
    await refreshRecord(record);
    await persist();
    await toast(t("toast.started"));
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function stopPreview(): Promise<void> {
  const record = selected.value;
  if (!record) return;
  busy.value = true;
  try {
    await sol.developer.stop(record.id, options());
    await refreshRecord(record);
    await toast(t("toast.stopped"));
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function reloadPreview(): Promise<void> {
  const record = selected.value;
  if (!record) return;
  busy.value = true;
  try {
    await sol.developer.reload(record.id, options());
    await refreshRecord(record);
    await toast(t("toast.reloaded"));
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function validateProject(): Promise<void> {
  const record = selected.value;
  if (!record) return;
  busy.value = true;
  try {
    const diagnostics = await sol.developer.validate(record.root, options());
    await refreshRecord(record);
    if (diagnostics.length) {
      const [first] = diagnostics;
      fail(new Error(`${first.path}: ${first.message}`));
    } else {
      await toast(t("detail.validateOk"));
    }
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function openPreview(): Promise<void> {
  const record = selected.value;
  if (!record?.info) return;
  try {
    await sol.developer.open(record.info.id, options());
  } catch (cause) {
    fail(cause);
  }
}

async function packageProject(): Promise<void> {
  const record = selected.value;
  if (!record) return;
  const destination = await pickDirectory();
  if (!destination) return;
  busy.value = true;
  try {
    const result = await sol.developer.package(record.root, destination.pathToken, options());
    await toast(t("toast.packaged", { path: result.path }));
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

async function revealProject(record: ProjectRecord | null = selected.value): Promise<void> {
  if (!record) return;
  try {
    await sol.developer.reveal(record.root, options());
  } catch (cause) {
    fail(cause);
  }
}

async function removeProject(record: ProjectRecord): Promise<void> {
  const confirmed = await sol.ui
    .confirm({
      title: t("confirm.removeTitle"),
      message: t("confirm.removeMessage"),
    })
    .catch(() => false);
  if (!confirmed) return;
  busy.value = true;
  try {
    if (record.info?.development) {
      await sol.developer.stop(record.id, options()).catch(() => undefined);
    }
    projects.value = projects.value.filter((item) => item.root !== record.root);
    if (selectedRoot.value === record.root) selectedRoot.value = projects.value[0]?.root ?? null;
    previousRoot = selectedRoot.value;
    await persist();
    await toast(t("toast.removed"));
  } catch (cause) {
    fail(cause);
  } finally {
    busy.value = false;
  }
}

function updateDevUrl(value: string): void {
  const record = selected.value;
  if (!record) return;
  record.devUrl = value;
  void persist();
}

async function copyCommand(text: string): Promise<void> {
  const ctx = context.value;
  if (!ctx) return;
  try {
    await sol.clipboard.writeText(text, { invocationId: ctx.invocationId, signal: ctx.signal });
    await toast(t("detail.copied"));
  } catch (cause) {
    fail(cause);
  }
}
</script>

<template>
  <div class="flex h-full min-h-0">
    <ProjectList
      :projects="projects"
      :selected="selectedRoot"
      :busy="busy"
      @create="newProject"
      @open="openProject"
      @select="selectProject"
      @reveal="revealProject"
      @remove="removeProject"
    />
    <main class="min-w-0 flex-1">
      <NewProjectForm
        v-if="creating"
        :busy="busy"
        :pick-parent="pickDirectory"
        :pick-file="pickFile"
        @create="createProject"
        @cancel="cancelCreate"
      />
      <ProjectDetail
        v-else-if="selected"
        :record="selected"
        :busy="busy"
        :copy-command="copyCommand"
        :pick-file="pickFile"
        @save="saveProject"
        @start-preview="startPreview"
        @stop-preview="stopPreview"
        @open-preview="openPreview"
        @reload-preview="reloadPreview"
        @validate="validateProject"
        @package="packageProject"
        @reveal="revealProject"
        @update-dev-url="updateDevUrl"
      />
      <div v-else class="flex h-full flex-col items-center justify-center px-8 text-center">
        <span
          class="flex size-12 items-center justify-center rounded-2xl bg-muted text-muted-foreground"
        >
          <PhWrench class="size-6" weight="fill" />
        </span>
        <p class="mt-3 text-sm font-medium">{{ t("app.emptyTitle") }}</p>
        <p class="mt-1 max-w-sm text-xs text-muted-foreground">{{ t("app.emptyHint") }}</p>
        <button
          type="button"
          class="mt-4 text-xs font-medium text-primary hover:underline"
          @click="newProject"
        >
          {{ t("app.new") }}
        </button>
      </div>
    </main>
  </div>
</template>
