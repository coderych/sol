<script setup lang="ts">
import { computed, ref, onBeforeUnmount } from "vue";
import { sol, type InvocationContext } from "@sol/sdk";
import { Button, Input, ScrollArea } from "@sol/ui";

interface StreamState {
  state: "idle" | "streaming" | "done" | "error";
  delta: string;
  final: string;
  status: number | null;
  fallback: string;
  error: string;
  events: number;
}

const context = ref<InvocationContext | null>(null);
const draft = ref("");
const error = ref("");
const entries = ref(0);
const streamState = ref<StreamState | null>(null);
const streamMode = computed(() => context.value?.commandCode === "stream");
let controller: AbortController | undefined;
let streamToken = 0;

/** 从完整 SSE 文本重建增量文本：仅用于验证最终 body 对账。 */
function reconcile(body: string): string {
  let text = "";
  for (const line of body.split(/\r?\n/)) {
    if (!line.startsWith("data:")) continue;
    const data = line.slice(5).trimStart();
    if (!data || data === "[DONE]") continue;
    try {
      const parsed = JSON.parse(data) as { delta?: unknown };
      if (typeof parsed.delta === "string") text += parsed.delta;
    } catch {
      // 非 JSON 事件在测试视图里忽略。
    }
  }
  return text;
}

/** 保留错误码，便于 e2e 区分 TIMEOUT 与 CANCELLED。 */
function describe(cause: unknown): string {
  if (typeof cause === "object" && cause) {
    const { code, message } = cause as { code?: unknown; message?: unknown };
    if (typeof code === "string" && typeof message === "string") return `${code}: ${message}`;
  }
  return String(cause);
}

async function startStream(ctx: InvocationContext): Promise<void> {
  controller?.abort();
  const local = new AbortController();
  controller = local;
  const token = ++streamToken;
  const state: StreamState = {
    state: "streaming",
    delta: "",
    final: "",
    status: null,
    fallback: "",
    error: "",
    events: 0,
  };
  const publish = (patch: Partial<StreamState> = {}) => {
    Object.assign(state, patch);
    if (token === streamToken) streamState.value = { ...state };
  };
  publish();
  try {
    const url = new URL(ctx.query);
    const idle = Number(url.searchParams.get("idle") ?? "");
    url.searchParams.delete("idle");
    const response = await sol.http.stream(
      {
        url: url.toString(),
        stream: true,
        responseType: "text",
        ...(Number.isFinite(idle) && idle > 0 ? { idleTimeoutMs: idle } : {}),
      },
      {
        invocationId: ctx.invocationId,
        signal: local.signal,
        onEvent: (data) => {
          if (token !== streamToken) return;
          state.events++;
          if (data === "[DONE]") return;
          try {
            const parsed = JSON.parse(data) as { delta?: unknown };
            if (typeof parsed.delta === "string") publish({ delta: state.delta + parsed.delta });
          } catch {
            publish({ delta: state.delta + data });
          }
        },
      },
    );
    if (token !== streamToken) return;
    if (response.status >= 200 && response.status < 300) {
      const body =
        typeof response.body === "string" ? response.body : JSON.stringify(response.body);
      let fallback = "";
      if (!state.events) {
        try {
          const parsed = JSON.parse(body) as { message?: unknown };
          fallback = typeof parsed.message === "string" ? parsed.message : JSON.stringify(parsed);
        } catch {
          fallback = "";
        }
      }
      publish({
        status: response.status,
        final: reconcile(body),
        fallback,
        state: "done",
      });
    } else {
      publish({
        status: response.status,
        error: `HTTP ${response.status}: ${
          typeof response.body === "string" ? response.body : JSON.stringify(response.body)
        }`,
        state: "error",
      });
    }
  } catch (cause) {
    if (token !== streamToken) return;
    publish({ error: describe(cause), state: "error" });
  } finally {
    if (token === streamToken) controller = undefined;
  }
}

function cancelStream(): void {
  controller?.abort();
}

const unsubscribe = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  entries.value++;
  if (ctx.commandCode === "stream") void startStream(ctx);
});
async function copy(): Promise<void> {
  const ctx = context.value;
  if (!ctx) return;
  try {
    await sol.clipboard.writeText(ctx.input?.kind === "text" ? ctx.input.text : ctx.query, {
      invocationId: ctx.invocationId,
      signal: ctx.signal,
    });
  } catch (cause) {
    error.value = String(cause);
  }
}
void sol.commands.ready();
onBeforeUnmount(() => {
  streamToken++;
  controller?.abort();
  unsubscribe();
});
</script>
<template>
  <ScrollArea class="h-full"
    ><div class="space-y-4 p-4">
      <template v-if="streamMode">
        <h1 class="text-lg font-semibold">SDK 流式请求</h1>
        <p class="text-xs text-muted-foreground" data-testid="stream-invocation">
          {{ context?.invocationId }}
        </p>
        <p class="text-sm">
          状态：<span
            data-testid="stream-state"
            :data-streaming="streamState?.state === 'streaming'"
            >{{ streamState?.state ?? "idle" }}</span
          >
          <span v-if="streamState?.status !== null" data-testid="stream-status">
            状态码 {{ streamState?.status }}</span
          >
        </p>
        <Button
          data-testid="stream-cancel"
          :disabled="streamState?.state !== 'streaming'"
          @click="cancelStream"
          >取消流式请求</Button
        >
        <p class="text-sm text-muted-foreground">增量文本：</p>
        <pre
          data-testid="stream-delta"
          class="select-text whitespace-pre-wrap break-all rounded-md border border-border p-3 text-sm"
          >{{ streamState?.delta }}</pre>
        <p class="text-sm text-muted-foreground">最终对账文本：</p>
        <pre
          data-testid="stream-final"
          class="select-text whitespace-pre-wrap break-all rounded-md border border-border p-3 text-sm"
          >{{ streamState?.final }}</pre>
        <p v-if="streamState?.fallback" data-testid="stream-fallback" class="text-sm">
          {{ streamState.fallback }}
        </p>
        <p
          v-if="streamState?.error"
          role="alert"
          data-testid="stream-error"
          class="text-sm text-destructive"
        >
          {{ streamState.error }}
        </p>
      </template>
      <template v-else>
        <h1 class="text-lg font-semibold">输入与页面状态</h1>
        <p class="text-sm text-muted-foreground">
          进入次数：{{ entries }}。分离后草稿与滚动位置应保留。
        </p>
        <Input v-model="draft" placeholder="输入草稿，再分离窗口" />
        <Button @click="copy">复制当前输入</Button>
        <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
        <pre
          class="select-text whitespace-pre-wrap break-all rounded-md border border-border p-3 text-sm"
          >{{
            JSON.stringify(
              context && {
                query: context.query,
                trigger: context.trigger,
                input: context.input,
                invocationId: context.invocationId,
                sessionId: context.sessionId,
              },
              null,
              2,
            )
          }}</pre>
        <p
          v-for="row in 30"
          :key="row"
          class="border-b border-border py-2 text-sm text-muted-foreground"
        >
          状态验证 {{ row }}
        </p>
      </template>
    </div></ScrollArea
  >
</template>
