<script setup lang="ts">
import { onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { PhGithubLogo } from "@phosphor-icons/vue";
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  Input,
  Label,
} from "@sol/ui";
import { useI18n } from "@/composables/use-i18n";
import { asHostError, host } from "@/lib/host";
import type { WorkspaceLogin, WorkspaceStatus } from "@/lib/workspace";

const open = defineModel<boolean>("open", { default: false });
const emit = defineEmits<{ authenticated: [status: WorkspaceStatus]; closed: [] }>();
const { t } = useI18n();
const email = ref("");
const password = ref("");
const register = ref(false);
const confirmation = ref(false);
const error = ref("");
const pending = shallowRef<WorkspaceLogin>();

function setMode(signup: boolean): void {
  register.value = signup;
  password.value = "";
  confirmation.value = false;
  error.value = "";
}

function reset(): void {
  const request = pending.value;
  pending.value = undefined;
  if (request?.method === "github")
    void host.workspaceCancelGithub(request.attempt).catch(() => {});
  email.value = "";
  setMode(false);
}

watch(
  open,
  (visible) => {
    if (!visible) reset();
  },
  { flush: "sync" },
);
onBeforeUnmount(reset);

async function authenticate(method: WorkspaceLogin["method"]): Promise<void> {
  if (pending.value) return;
  const request: WorkspaceLogin =
    method === "github"
      ? { method, attempt: crypto.randomUUID() }
      : { method, email: email.value.trim(), password: password.value, register: register.value };
  pending.value = request;
  error.value = "";
  confirmation.value = false;
  try {
    const status = await host.workspaceAuthenticate(request);
    if (pending.value !== request) return;
    pending.value = undefined;
    if (status) {
      emit("authenticated", status);
      open.value = false;
    } else {
      setMode(false);
      confirmation.value = true;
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
      class="max-h-[calc(100vh-2rem)] w-[404px] gap-4 overflow-y-auto p-6 sm:max-w-[404px]"
      @close-auto-focus.prevent="emit('closed')"
    >
      <header class="flex items-center gap-3 pr-4">
        <img
          :src="'/app-icon.png'"
          alt=""
          draggable="false"
          class="size-11 shrink-0 rounded-[10px]"
        />
        <div class="min-w-0">
          <DialogTitle class="text-base font-semibold tracking-[-0.01em]">{{
            t(register ? "workspace.registerTitle" : "workspace.signInTitle")
          }}</DialogTitle>
          <DialogDescription class="mt-0.5 text-[11px] text-muted-foreground">{{
            t(register ? "workspace.registerNote" : "workspace.authNote")
          }}</DialogDescription>
        </div>
      </header>
      <Button
        type="button"
        variant="outline"
        class="h-[38px] w-full gap-2"
        :disabled="!!pending"
        @click="authenticate('github')"
      >
        <PhGithubLogo class="size-4" aria-hidden="true" />{{
          t(pending?.method === "github" ? "workspace.working" : "workspace.github")
        }}
      </Button>
      <div
        class="-my-0.5 flex items-center gap-2.5 text-[10px] tracking-[0.08em] text-muted-foreground uppercase"
      >
        <span class="h-px flex-1 bg-border" />{{ t("workspace.orEmail")
        }}<span class="h-px flex-1 bg-border" />
      </div>
      <form class="grid gap-[13px]" @submit.prevent="authenticate('email')">
        <div class="grid gap-1.5">
          <Label for="workspace-email" class="text-[11px] text-muted-foreground">{{
            t("workspace.email")
          }}</Label>
          <Input
            id="workspace-email"
            v-model="email"
            type="email"
            class="h-9"
            :placeholder="t('workspace.email')"
            autocomplete="email"
            maxlength="254"
            required
            :disabled="!!pending"
          />
        </div>
        <div class="grid gap-1.5">
          <Label for="workspace-password" class="text-[11px] text-muted-foreground">{{
            t("workspace.password")
          }}</Label>
          <Input
            id="workspace-password"
            v-model="password"
            type="password"
            class="h-9"
            :placeholder="t('workspace.password')"
            :autocomplete="register ? 'new-password' : 'current-password'"
            maxlength="1024"
            required
            :disabled="!!pending"
          />
        </div>
        <p
          v-if="pending?.method === 'github' || confirmation"
          role="status"
          class="rounded-lg bg-muted px-2.5 py-2 text-[11px] text-muted-foreground"
        >
          {{ t(confirmation ? "workspace.confirmEmail" : "workspace.githubWaiting") }}
        </p>
        <p
          v-if="error"
          role="alert"
          class="rounded-lg bg-background px-2.5 py-2 text-[11px] text-destructive"
        >
          {{ error }}
        </p>
        <Button type="submit" class="mt-0.5 h-[38px]" :disabled="!!pending">{{
          t(
            pending?.method === "email"
              ? "workspace.working"
              : register
                ? "workspace.register"
                : "workspace.signIn",
          )
        }}</Button>
      </form>
      <p class="flex flex-wrap items-center justify-center gap-1 text-[11px] text-muted-foreground">
        {{ t(register ? "workspace.hasAccount" : "workspace.noAccount") }}
        <button
          type="button"
          class="cursor-pointer text-foreground underline-offset-2 hover:underline"
          :disabled="!!pending"
          @click="setMode(!register)"
        >
          {{ t(register ? "workspace.signIn" : "workspace.createAccount") }}
        </button>
      </p>
    </DialogContent>
  </Dialog>
</template>
