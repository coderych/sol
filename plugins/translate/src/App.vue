<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, reactive, ref, watch } from "vue";
import { sol, SolError, type InvocationContext, type JsonObject } from "@sol/sdk";
import {
  Button,
  EmptyState,
  Kbd,
  ScrollArea,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@sol/ui";
import {
  PhArrowsLeftRight,
  PhCircleNotch,
  PhCopy,
  PhGlobe,
  PhLightbulb,
  PhTranslate,
  PhWarningCircle,
  PhX,
} from "@phosphor-icons/vue";
import ModeSwitch from "./components/ModeSwitch.vue";
import { renderMarkdown } from "./lib/markdown.js";
import {
  DEFAULT_MODE,
  DEFAULT_PROVIDER,
  DEFAULT_TARGET,
  MODE_LABELS,
  TARGET_LABELS,
  TARGET_LANGUAGES,
  buildRequest,
  emptyInputMessage,
  failureMessage,
  initialProvider,
  isTargetLanguage,
  isTranslationMode,
  missingKeyMessage,
  parseFullStream,
  parseStreamEvent,
  parseStreamFallback,
  providerConfigured,
  providerOptions,
  readableError,
  readPreferences,
  secretFieldFor,
  stripTrigger,
  type ProviderConfig,
  type SecretPresence,
  type TargetLanguage,
  type TranslationMode,
} from "./lib/translate.js";

const context = ref<InvocationContext | null>(null);
const source = ref("");
const sourceInput = ref<HTMLTextAreaElement | null>(null);
const result = ref("");
const providerId = ref<string | null>(null);
const target = ref<TargetLanguage>(DEFAULT_TARGET);
const mode = ref<TranslationMode>(DEFAULT_MODE);
const providers = ref<ProviderConfig[]>([]);
const secretPresence = reactive<Record<string, boolean>>({});
const defaultProvider = ref<string>(DEFAULT_PROVIDER);
const busy = ref(false);
const streaming = ref(false);
const copied = ref(false);
const stateLoaded = ref(false);
const slotTouched = ref(false);
const targetTouched = ref(false);
const httpNeedsAuth = ref(false);
const authorizing = ref(false);
let settingsRevision = 0;
let settingsValues: JsonObject = {};

let requestToken = 0;
let enterToken = 0;
let copiedTimer: ReturnType<typeof setTimeout> | undefined;
let activeAbort: AbortController | null = null;

const canTranslate = computed(() => source.value.trim().length > 0);
const modeLabel = computed(() => MODE_LABELS[mode.value]);
const otherMode = computed<TranslationMode>(() =>
  mode.value === "translate" ? "explain" : "translate",
);
const markdownSource = ref("");
let markdownFrame: number | undefined;

// 流式期间把 Markdown 重渲染节流到每帧一次，清空或结束时立即对齐完整文本。
watch(result, (value) => {
  if (value && streaming.value) {
    if (markdownFrame !== undefined) return;
    markdownFrame = requestAnimationFrame(() => {
      markdownFrame = undefined;
      markdownSource.value = result.value;
    });
    return;
  }
  if (markdownFrame !== undefined) {
    cancelAnimationFrame(markdownFrame);
    markdownFrame = undefined;
  }
  markdownSource.value = value;
});

const renderedResult = computed(() =>
  mode.value === "explain" && markdownSource.value ? renderMarkdown(markdownSource.value) : "",
);
const preferences = computed(() => ({
  target: target.value,
  activeProvider: defaultProvider.value,
  providers: providers.value,
}));
const options = computed(() => providerOptions(preferences.value, secretPresence));
const currentProvider = computed(() =>
  providerId.value
    ? (providers.value.find((provider) => provider.id === providerId.value) ?? null)
    : null,
);
const currentAvailable = computed(
  () =>
    currentProvider.value !== null &&
    providerConfigured(currentProvider.value) &&
    secretPresence[currentProvider.value.id],
);

function notify(message: string, tone: "warning" | "error" = "error"): void {
  void sol.ui.toast({ message, tone }).catch(() => {});
}

function isCancelled(cause: unknown): boolean {
  return cause instanceof SolError && cause.code === "CANCELLED";
}

let settingsApplySeq = 0;

async function applySettingsSnapshot(values: JsonObject, revision: number): Promise<void> {
  if (revision < settingsRevision) return;
  const seq = ++settingsApplySeq;
  settingsRevision = revision;
  settingsValues = { ...values };
  const prefs = readPreferences(values);
  const [entries, authStatus] = await Promise.all([
    Promise.all(
      prefs.providers.map(
        async (provider) =>
          [provider.id, await sol.settings.hasSecret(secretFieldFor(provider.id))] as const,
      ),
    ),
    sol.http.getAuthStatus().catch(() => null),
  ]);
  if (seq !== settingsApplySeq) return;
  const presenceMap: SecretPresence = Object.fromEntries(entries);
  if (!targetTouched.value) target.value = prefs.target;
  defaultProvider.value = prefs.activeProvider;
  providers.value = prefs.providers;
  for (const key of Object.keys(secretPresence)) delete secretPresence[key];
  Object.assign(secretPresence, presenceMap);
  if (!slotTouched.value || !prefs.providers.some((p) => p.id === providerId.value)) {
    providerId.value = initialProvider(prefs, presenceMap);
  }
  if (authStatus) {
    httpNeedsAuth.value = authStatus.scopes.length > 0 && !authStatus.authorized;
  }
}

async function loadState(): Promise<void> {
  try {
    const snapshot = await sol.settings.get();
    await applySettingsSnapshot(snapshot.values, snapshot.revision);
  } finally {
    stateLoaded.value = true;
  }
}

async function authorizeHttp(): Promise<void> {
  if (authorizing.value) return;
  authorizing.value = true;
  try {
    const ctx = context.value;
    const status = await sol.http.authorize(
      ctx ? { invocationId: ctx.invocationId, signal: ctx.signal } : undefined,
    );
    httpNeedsAuth.value = status.scopes.length > 0 && !status.authorized;
    if (status.authorized && source.value.trim()) {
      void translate();
    } else if (status.error) {
      notify(status.error);
    }
  } catch (cause) {
    if (!isCancelled(cause)) notify(readableError(cause));
  } finally {
    authorizing.value = false;
  }
}

function onMarkdownClick(event: MouseEvent): void {
  const targetEl = event.target instanceof HTMLElement ? event.target : null;
  const anchor = targetEl?.closest("a[href]");
  if (!anchor) return;
  const href = anchor.getAttribute("href")?.trim() ?? "";
  if (!href) return;
  event.preventDefault();
  if (/^(?:https?:|mailto:)/i.test(href)) {
    const ctx = context.value;
    void sol.system
      .openUrl(href, ctx ? { invocationId: ctx.invocationId, signal: ctx.signal } : undefined)
      .catch((cause) => {
        notify(cause instanceof Error ? cause.message : "打开链接失败");
      });
  }
}

async function handleEnter(prefill: string, token: number): Promise<void> {
  copied.value = false;
  let settingsFailed = false;
  try {
    await loadState();
  } catch (cause) {
    settingsFailed = true;
    if (token !== enterToken) return;
    notify(readableError(cause));
  }
  if (token !== enterToken) return;
  if (prefill && !settingsFailed) await translate();
}

const unsubscribe = sol.lifecycle.onEnter((ctx) => {
  context.value = ctx;
  const inputText = ctx.input?.kind === "text" ? ctx.input.text.trim() : "";
  const prefill = inputText || stripTrigger(ctx.query);
  if (prefill) source.value = prefill;
  void nextTick(() => sourceInput.value?.focus());
  void handleEnter(prefill, ++enterToken);
});

const unsubscribeShow = sol.lifecycle.onShow(() => {
  void nextTick(() => sourceInput.value?.focus());
});

const unsubscribeSettings = sol.settings.onChange((snapshot) => {
  void applySettingsSnapshot(snapshot.values, snapshot.revision).catch(() => {});
});

/** 把宿主会话的取消信号与本地流取消合并成一个 AbortSignal。 */
function linkAbortSignal(base: AbortSignal, controller: AbortController): AbortSignal {
  if (base.aborted) {
    controller.abort();
    return controller.signal;
  }
  const onAbort = () => controller.abort();
  base.addEventListener("abort", onAbort, { once: true });
  controller.signal.addEventListener("abort", () => base.removeEventListener("abort", onAbort), {
    once: true,
  });
  return controller.signal;
}

async function translate(): Promise<void> {
  const ctx = context.value;
  const text = source.value.trim();
  if (!ctx) {
    notify("窗口尚未就绪，请重新打开翻译。");
    return;
  }
  if (!text) {
    notify(emptyInputMessage(mode.value));
    return;
  }
  const provider = currentProvider.value;
  if (!provider) {
    notify("请先在插件设置中添加供应商");
    return;
  }
  if (!providerConfigured(provider)) {
    notify("供应商配置不完整，请检查名称、BaseURL 与模型");
    return;
  }
  if (!secretPresence[provider.id]) {
    notify(missingKeyMessage(provider.name));
    return;
  }
  const token = ++requestToken;
  activeAbort?.abort();
  const abort = new AbortController();
  activeAbort = abort;
  busy.value = true;
  streaming.value = true;
  copied.value = false;
  result.value = "";
  let accepting = true;
  let hasDelta = false;
  let streamError: unknown = null;
  try {
    const request = buildRequest(provider, text, target.value, mode.value, { stream: true });
    const response = await sol.http.stream(request, {
      invocationId: ctx.invocationId,
      signal: linkAbortSignal(ctx.signal, abort),
      onEvent: (data) => {
        if (token !== requestToken || !accepting) return;
        try {
          const event = parseStreamEvent(provider, data);
          if (event.delta) {
            hasDelta = true;
            result.value += event.delta;
          }
        } catch (cause) {
          streamError = cause;
          abort.abort();
        }
      },
    });
    accepting = false;
    if (token !== requestToken) return;
    if (streamError) throw streamError;
    // 非 2xx 一律按错误体处理：即使 body 里恰好含有 data: 增量也不能当作译文。
    if (response.status < 200 || response.status >= 300) {
      throw new Error(failureMessage(provider, response));
    }
    // 最终以完整 SSE body 对账，避免最后一批增量晚于 Promise resolve 而截断。
    const complete = parseFullStream(provider, response.body);
    if (complete) {
      result.value = complete;
    } else if (!hasDelta) {
      // 服务端忽略 stream 并返回普通 JSON 时回退一次非流式解析。
      result.value = parseStreamFallback(provider, response);
    }
  } catch (cause) {
    if (token !== requestToken) return;
    const error = streamError ?? cause;
    if (error === cause && isCancelled(cause)) return;
    if (error instanceof SolError && error.code === "PERMISSION_DENIED") {
      httpNeedsAuth.value = true;
    }
    const message = readableError(error);
    notify(
      result.value ? `${message}（已保留部分结果）` : message,
      result.value ? "warning" : "error",
    );
  } finally {
    accepting = false;
    if (token === requestToken) {
      busy.value = false;
      streaming.value = false;
      if (activeAbort === abort) activeAbort = null;
    }
  }
}

function clearAll(): void {
  source.value = "";
  result.value = "";
  copied.value = false;
}

async function copyResult(): Promise<void> {
  const ctx = context.value;
  if (!ctx || !result.value) return;
  try {
    await sol.clipboard.writeText(result.value, {
      invocationId: ctx.invocationId,
      signal: ctx.signal,
    });
    copied.value = true;
    if (copiedTimer) clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => {
      copied.value = false;
    }, 1500);
  } catch (cause) {
    if (isCancelled(cause)) return;
    notify(readableError(cause));
  }
}

function selectProvider(value: unknown): void {
  if (busy.value || typeof value !== "string") return;
  const option = options.value.find((candidate) => candidate.config.id === value);
  if (!option) return;
  if (!option.usable) {
    notify(missingKeyMessage(option.config.name));
    return;
  }
  providerId.value = value;
  defaultProvider.value = value;
  slotTouched.value = true;
  copied.value = false;
  void sol.settings
    .set({ ...settingsValues, activeProvider: value }, { expectedRevision: settingsRevision })
    .then((snapshot) => {
      settingsRevision = snapshot.revision;
      settingsValues = { ...snapshot.values };
    })
    .catch((cause) => {
      notify(cause instanceof Error ? cause.message : "保存默认供应商失败");
    });
}

function selectTarget(value: unknown): void {
  if (busy.value || !isTargetLanguage(value)) return;
  target.value = value;
  targetTouched.value = true;
}

function selectMode(value: unknown): void {
  if (busy.value || !isTranslationMode(value) || value === mode.value) return;
  mode.value = value;
  result.value = "";
  copied.value = false;
}

function toggleMode(): void {
  if (busy.value) return;
  mode.value = otherMode.value;
  result.value = "";
  copied.value = false;
}

function submit(): void {
  void translate();
}

/** Enter 触发翻译；Ctrl/Cmd/Shift+Enter 保留换行，输入法组合期间的 Enter 不拦截。 */
function handleComposerKeydown(event: KeyboardEvent): void {
  if (event.key !== "Enter" || event.isComposing || event.keyCode === 229) return;
  if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  submit();
}

function refreshAvailability(): void {
  void loadState().catch(() => {});
}

window.addEventListener("focus", refreshAvailability);

onBeforeUnmount(() => {
  unsubscribe();
  unsubscribeShow();
  unsubscribeSettings();
  window.removeEventListener("focus", refreshAvailability);
  activeAbort?.abort();
  if (copiedTimer) clearTimeout(copiedTimer);
  if (markdownFrame !== undefined) cancelAnimationFrame(markdownFrame);
});

void sol.commands.ready();
</script>

<template>
  <div class="@container/translate flex h-full min-h-0 flex-col bg-background text-foreground">
    <div
      class="relative grid min-h-0 flex-1 grid-rows-2 @min-[640px]/translate:grid-cols-2 @min-[640px]/translate:grid-rows-1"
    >
      <section class="flex min-h-0 flex-col overflow-hidden bg-sidebar/75" aria-label="原文">
        <header class="flex h-11 shrink-0 items-center gap-1.5 border-b border-border-subtle px-3">
          <span
            class="flex items-center gap-1.5 rounded-md border border-border-subtle bg-card px-2 py-1 text-xs font-medium text-muted-foreground shadow-[var(--shadow-xs)]"
          >
            <PhGlobe class="size-3.5 text-muted-foreground" aria-hidden="true" />
            {{ mode === "explain" ? "报错/日志" : "自动检测" }}
          </span>
          <PhArrowsLeftRight class="size-3.5 text-muted-foreground/55" aria-hidden="true" />
          <Select :model-value="target" :disabled="busy" @update:model-value="selectTarget">
            <SelectTrigger
              size="sm"
              class="h-7 min-w-24 gap-1 rounded-md border-transparent bg-transparent px-2 text-xs font-medium shadow-none hover:bg-hover-background"
              aria-label="目标语言"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent position="popper" side="bottom" align="start" :side-offset="4">
              <SelectItem v-for="item in TARGET_LANGUAGES" :key="item" :value="item">
                {{ TARGET_LABELS[item] }}
              </SelectItem>
            </SelectContent>
          </Select>
          <span
            class="ml-auto hidden items-center gap-1 text-[11px] text-muted-foreground/75 @min-[640px]/translate:inline-flex"
          >
            <Kbd size="xs">↵</Kbd>
          </span>
          <Button
            v-if="source || result"
            variant="ghost"
            size="icon-xs"
            :class="source || result ? '' : 'ml-auto'"
            aria-label="清空"
            title="清空"
            :disabled="busy"
            @click="clearAll"
          >
            <PhX class="size-3.5" />
          </Button>
        </header>
        <textarea
          ref="sourceInput"
          v-model="source"
          class="min-h-0 w-full flex-1 resize-none bg-transparent px-4 pb-4 pt-3.5 text-[15px] leading-relaxed outline-none placeholder:text-muted-foreground/65"
          :placeholder="
            mode === 'explain'
              ? '粘贴报错信息或日志，按回车确认解释'
              : '请输入要翻译的文本，按回车确认翻译'
          "
          :aria-label="mode === 'explain' ? '要解释的内容' : '要翻译的内容'"
          spellcheck="false"
          @keydown="handleComposerKeydown"
        ></textarea>
      </section>

      <div
        class="pointer-events-none absolute inset-0 hidden items-center justify-center @min-[640px]/translate:flex"
      >
        <Button
          variant="outline"
          size="icon"
          class="pointer-events-auto size-9 rounded-full border-border bg-card text-foreground shadow-[var(--shadow-popover)] hover:bg-accent"
          :disabled="busy"
          :aria-label="`当前${modeLabel}，点击切换为${MODE_LABELS[otherMode]}`"
          :title="`当前：${modeLabel}，点击切换`"
          @click="toggleMode"
        >
          <PhCircleNotch
            v-if="busy"
            class="size-3.5 animate-spin text-muted-foreground"
            aria-hidden="true"
          />
          <PhTranslate v-else-if="mode === 'translate'" class="size-4" aria-hidden="true" />
          <PhLightbulb v-else class="size-4" aria-hidden="true" />
        </Button>
      </div>

      <section
        class="flex min-h-0 flex-col overflow-hidden border-t border-border-subtle bg-background @min-[640px]/translate:border-t-0 @min-[640px]/translate:border-l"
        :aria-label="mode === 'explain' ? '解释结果' : '译文'"
      >
        <header class="flex h-11 shrink-0 items-center gap-1.5 border-b border-border-subtle px-3">
          <Select
            v-if="options.length"
            :model-value="providerId ?? undefined"
            :disabled="busy"
            @update:model-value="selectProvider"
          >
            <SelectTrigger
              size="sm"
              class="h-7 min-w-32 gap-1.5 rounded-md border-border-subtle bg-card px-2 text-xs shadow-[var(--shadow-xs)] hover:bg-hover-background"
              :class="stateLoaded && !currentAvailable ? 'bg-destructive/10' : ''"
              :title="
                stateLoaded && currentProvider && !currentAvailable
                  ? missingKeyMessage(currentProvider.name)
                  : '切换供应商'
              "
              aria-label="翻译供应商"
            >
              <PhTranslate class="size-3.5 text-muted-foreground" />
              <span class="min-w-0 flex-1 truncate text-left">
                {{ currentProvider?.name || "选择供应商" }}
              </span>
              <PhWarningCircle
                v-if="stateLoaded && !currentAvailable"
                class="size-3.5 text-destructive"
                aria-hidden="true"
              />
            </SelectTrigger>
            <SelectContent position="popper" side="bottom" align="start" :side-offset="4">
              <SelectItem
                v-for="option in options"
                :key="option.config.id"
                :value="option.config.id"
                :disabled="!option.usable"
              >
                <span class="flex w-full items-center justify-between gap-3">
                  <span class="min-w-0 truncate">{{ option.config.name }}</span>
                  <span v-if="!option.usable" class="text-xs text-muted-foreground">
                    {{ option.reason }}
                  </span>
                </span>
              </SelectItem>
            </SelectContent>
          </Select>
          <span
            v-else
            class="flex h-8 items-center gap-1.5 rounded-full bg-muted/60 px-2.5 text-xs text-muted-foreground"
          >
            <PhTranslate class="size-3.5" aria-hidden="true" />
            {{ stateLoaded ? "未配置供应商" : "读取配置…" }}
          </span>
          <span
            v-if="busy"
            role="status"
            class="flex items-center gap-1 text-xs text-muted-foreground"
          >
            <PhCircleNotch class="size-3 animate-spin" aria-hidden="true" />{{ modeLabel }}中
          </span>
          <Button variant="ghost" size="xs" class="ml-auto" :disabled="!result" @click="copyResult">
            <PhCopy class="size-3" />{{ copied ? "已复制" : "复制" }}
          </Button>
        </header>
        <div
          v-if="httpNeedsAuth"
          class="mx-3 mb-2 flex items-center justify-between gap-2 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs"
          role="alert"
        >
          <span class="min-w-0 text-amber-800 dark:text-amber-300">
            需要授权网络访问才能调用翻译接口
          </span>
          <Button
            size="xs"
            variant="outline"
            class="shrink-0"
            :disabled="authorizing"
            @click="authorizeHttp"
          >
            {{ authorizing ? "授权中…" : "授权网络访问" }}
          </Button>
        </div>
        <ScrollArea v-if="result || busy" class="min-h-0 flex-1">
          <div class="space-y-2 px-4 pb-4 pt-3">
            <div v-if="result" class="select-text break-words text-sm leading-relaxed">
              <div
                v-if="renderedResult"
                class="sol-markdown"
                :class="{ 'sol-markdown-streaming': streaming }"
                @click="onMarkdownClick"
                v-html="renderedResult"
              ></div>
              <p v-else class="whitespace-pre-wrap">
                {{ result
                }}<span v-if="streaming" class="sol-stream-caret" aria-hidden="true"></span>
              </p>
            </div>
            <p v-if="busy && !result" class="text-sm text-muted-foreground">正在{{ modeLabel }}…</p>
          </div>
        </ScrollArea>
        <EmptyState
          v-else
          class="flex-1"
          :title="
            options.length ? `${modeLabel}结果在此展示` : stateLoaded ? '还没有可用的供应商' : ''
          "
          :description="
            !options.length && stateLoaded
              ? '请到插件设置中添加供应商，保存 BaseURL、模型与 API Key 后即可使用。'
              : undefined
          "
        >
          <template #icon>
            <PhTranslate v-if="mode === 'translate'" class="size-5" aria-hidden="true" />
            <PhLightbulb v-else class="size-5" aria-hidden="true" />
          </template>
        </EmptyState>
      </section>
    </div>

    <footer class="flex shrink-0 items-center gap-2 px-3 py-3 @min-[640px]/translate:hidden">
      <ModeSwitch :model-value="mode" :disabled="busy" @update:model-value="selectMode" />
      <Button
        size="sm"
        class="flex-1"
        :disabled="busy || !canTranslate || !currentAvailable"
        :aria-busy="busy"
        @click="submit"
      >
        <PhCircleNotch v-if="busy" class="size-3.5 animate-spin" aria-hidden="true" />
        <PhTranslate v-else-if="mode === 'translate'" class="size-3.5" aria-hidden="true" />
        <PhLightbulb v-else class="size-3.5" aria-hidden="true" />
        {{ busy ? `正在${modeLabel}…` : modeLabel }}
      </Button>
    </footer>
  </div>
</template>
