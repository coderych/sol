<script setup lang="ts">
import { onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { PhGithubLogo } from "@phosphor-icons/vue";
import { Button, Dialog, DialogContent, DialogDescription, DialogTitle } from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";
import type { WorkspaceLogin, WorkspaceStatus } from "@/lib/workspace";

const open = defineModel<boolean>("open", { default: false });
const emit = defineEmits<{ authenticated: [status: WorkspaceStatus]; closed: [] }>();
const { t } = useI18n();
const error = ref("");
const pending = shallowRef<WorkspaceLogin>();

function reset(): void {
  const request = pending.value;
  pending.value = undefined;
  if (request) {
    void host.workspaceCancelGithub(request.attempt).catch(() => {});
  }
  error.value = "";
}

watch(
  open,
  (visible) => {
    if (!visible) reset();
  },
  { flush: "sync" },
);
onBeforeUnmount(reset);

async function authenticate(): Promise<void> {
  if (pending.value) return;
  const request: WorkspaceLogin = { method: "github", attempt: crypto.randomUUID() };
  pending.value = request;
  error.value = "";
  try {
    const status = await host.workspaceAuthenticate(request);
    if (pending.value !== request) return;
    pending.value = undefined;
    if (status) {
      emit("authenticated", status);
      open.value = false;
    }
  } catch (cause) {
    if (pending.value === request) error.value = asHostError(cause).message;
  } finally {
    if (pending.value === request) pending.value = undefined;
  }
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      class="max-h-[calc(100vh-2rem)] w-[380px] gap-4 overflow-y-auto p-6 sm:max-w-[380px]"
      @close-auto-focus.prevent="emit('closed')"
    >
      <header class="flex items-center gap-3 pr-4">
        <img
          :src="'/app-icon.png'"
          alt=""
          draggable="false"
          class="size-11 shrink-0 rounded-[10px] dark:invert"
        />
        <div class="min-w-0">
          <DialogTitle class="text-base font-semibold">{{
            t("workspace.signInTitle")
          }}</DialogTitle>
          <DialogDescription class="mt-0.5 text-xs text-muted-foreground">{{
            t("workspace.authNote")
          }}</DialogDescription>
        </div>
      </header>

      <Button
        type="button"
        variant="outline"
        class="h-[38px] w-full gap-2"
        :disabled="!!pending"
        @click="authenticate"
      >
        <PhGithubLogo class="size-4" aria-hidden="true" />{{
          t(pending ? "workspace.working" : "workspace.github")
        }}
      </Button>

      <p
        v-if="pending"
        role="status"
        class="rounded-lg bg-muted px-2.5 py-2 text-xs text-muted-foreground"
      >
        {{ t("workspace.githubWaiting") }}
      </p>

      <p
        v-if="error"
        role="alert"
        class="rounded-lg bg-background px-2.5 py-2 text-xs text-destructive"
      >
        {{ error }}
      </p>
    </DialogContent>
  </Dialog>
</template>
