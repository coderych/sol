<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import type { AudioDevice } from "@sol/sdk";
import {
  PhCaretDown as CaretDown,
  PhCheck as Check,
  PhCursor as Cursor,
  PhMicrophone as Microphone,
  PhMicrophoneSlash as MicrophoneSlash,
  PhRecord as Record,
  PhSpeakerHigh as SpeakerHigh,
  PhSpeakerSlash as SpeakerSlash,
  PhX as X,
} from "@phosphor-icons/vue";

const props = defineProps<{
  physWidth: number;
  physHeight: number;
  ratio: string;
  fps: 24 | 30 | 60;
  format: "mp4" | "gif";
  systemAudio: boolean;
  microphone: boolean;
  microphoneDeviceId: string | null;
  includeCursor: boolean;
  micDevices: AudioDevice[];
  stylePos: { transform: string; top: string };
  openUpward?: boolean;
}>();

const emit = defineEmits<{
  (e: "update:size", width: number, height: number): void;
  (e: "update:ratio", value: string): void;
  (e: "update:fps", value: 24 | 30 | 60): void;
  (e: "update:format", value: "mp4" | "gif"): void;
  (e: "update:systemAudio", value: boolean): void;
  (e: "update:microphone", enabled: boolean, deviceId: string | null): void;
  (e: "update:includeCursor", value: boolean): void;
  (e: "start"): void;
  (e: "cancel"): void;
}>();

const openMenu = ref<"" | "ratio" | "fps" | "format" | "sound">("");
const openSubMenu = ref<"" | "mic" | "sys">("");
const wInput = ref(String(props.physWidth));
const hInput = ref(String(props.physHeight));

const popPosClass = computed(() => (props.openUpward ? "bottom-9" : "top-9"));
const subPopPosClass = computed(() => (props.openUpward ? "bottom-9" : "top-9"));

const ratioLabel = computed(() => (props.ratio === "custom" ? "自定义" : props.ratio));

const activeMicLabel = computed(() => {
  if (!props.microphone) return "禁用";
  const found = props.micDevices.find((d) => d.id === props.microphoneDeviceId);
  return found?.name || props.micDevices[0]?.name || "默认麦克风";
});

const audioEnabled = computed(
  () => props.format !== "gif" && (props.systemAudio || props.microphone),
);

const audioTooltip = computed(() => {
  if (props.format === "gif") return "GIF 格式不支持录制声音";
  if (props.systemAudio && props.microphone) return "已开启：系统声音 + 麦克风";
  if (props.systemAudio) return "已开启：系统声音";
  if (props.microphone) return "已开启：麦克风";
  return "静音（未开启声音）";
});

function syncInputs() {
  wInput.value = String(props.physWidth);
  hInput.value = String(props.physHeight);
}

watch(
  () => [props.physWidth, props.physHeight] as const,
  () => {
    syncInputs();
  },
);

function commitSize() {
  const w = Number.parseInt(wInput.value, 10);
  const h = Number.parseInt(hInput.value, 10);
  emit(
    "update:size",
    Number.isFinite(w) ? Math.max(32, w) : props.physWidth,
    Number.isFinite(h) ? Math.max(32, h) : props.physHeight,
  );
}

function toggleMenu(name: "ratio" | "fps" | "format" | "sound") {
  openSubMenu.value = "";
  openMenu.value = openMenu.value === name ? "" : name;
}

function closeAll() {
  openMenu.value = "";
  openSubMenu.value = "";
}

onMounted(() => {
  window.addEventListener("pointerdown", closeAll);
});
onBeforeUnmount(() => {
  window.removeEventListener("pointerdown", closeAll);
});
</script>

<template>
  <div
    class="fixed left-3 z-30 flex w-max items-center gap-1.5 rounded-xl border border-border bg-popover/95 px-2.5 py-1.5 text-xs text-popover-foreground shadow-2xl backdrop-blur-md select-none"
    :style="stylePos"
    @pointerdown.stop
  >
    <span class="text-muted-foreground">宽:</span>
    <input
      :value="physWidth"
      type="number"
      min="32"
      step="2"
      class="h-7 w-14 rounded-md border border-input bg-background px-1.5 font-mono text-xs text-foreground outline-none focus:border-primary"
      @input="wInput = ($event.target as HTMLInputElement).value"
      @change="commitSize"
      @keydown.enter="commitSize"
      @blur="syncInputs"
    />
    <span class="text-muted-foreground">高:</span>
    <input
      :value="physHeight"
      type="number"
      min="32"
      step="2"
      class="h-7 w-14 rounded-md border border-input bg-background px-1.5 font-mono text-xs text-foreground outline-none focus:border-primary"
      @input="hInput = ($event.target as HTMLInputElement).value"
      @change="commitSize"
      @keydown.enter="commitSize"
      @blur="syncInputs"
    />

    <!-- 比例下拉 -->
    <div class="relative">
      <button
        type="button"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-border bg-background px-2.5 text-foreground hover:bg-accent"
        :class="{ 'border-primary bg-accent font-medium text-foreground': openMenu === 'ratio' }"
        @click.stop="toggleMenu('ratio')"
      >
        <span>{{ ratioLabel }}</span>
        <CaretDown class="size-3" />
      </button>
      <div
        v-if="openMenu === 'ratio'"
        :class="popPosClass"
        class="absolute left-0 z-40 flex items-center gap-1 rounded-xl border border-border bg-popover p-1.5 text-popover-foreground shadow-xl"
      >
        <button
          v-for="r in ['custom', '16:9', '9:16', '4:3', '1:1']"
          :key="r"
          type="button"
          class="h-7 rounded-md px-2.5 whitespace-nowrap hover:bg-accent"
          :class="{
            'bg-primary font-medium text-primary-foreground hover:bg-primary': ratio === r,
          }"
          @click="
            emit('update:ratio', r);
            closeAll();
          "
        >
          {{ r === "custom" ? "自定义" : r }}
        </button>
      </div>
    </div>

    <div class="mx-0.5 h-4 w-px bg-border" />

    <!-- 帧率下拉 -->
    <div class="relative">
      <button
        type="button"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-border bg-background px-2.5 text-foreground hover:bg-accent"
        :class="{ 'border-primary bg-accent font-medium text-foreground': openMenu === 'fps' }"
        @click.stop="toggleMenu('fps')"
      >
        <span>{{ fps }}fps</span>
        <CaretDown class="size-3" />
      </button>
      <div
        v-if="openMenu === 'fps'"
        :class="popPosClass"
        class="absolute left-0 z-40 flex items-center gap-1 rounded-xl border border-border bg-popover p-1.5 text-popover-foreground shadow-xl"
      >
        <button
          v-for="f in [60, 30, 24] as const"
          :key="f"
          type="button"
          class="h-7 rounded-md px-2.5 whitespace-nowrap hover:bg-accent"
          :class="{ 'bg-primary font-medium text-primary-foreground hover:bg-primary': fps === f }"
          @click="
            emit('update:fps', f);
            closeAll();
          "
        >
          {{ f }}fps
        </button>
      </div>
    </div>

    <!-- 格式下拉 -->
    <div class="relative">
      <button
        type="button"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-border bg-background px-2.5 text-foreground hover:bg-accent"
        :class="{ 'border-primary bg-accent font-medium text-foreground': openMenu === 'format' }"
        @click.stop="toggleMenu('format')"
      >
        <span>{{ format.toUpperCase() }}</span>
        <CaretDown class="size-3" />
      </button>
      <div
        v-if="openMenu === 'format'"
        :class="popPosClass"
        class="absolute left-0 z-40 flex items-center gap-1 rounded-xl border border-border bg-popover p-1.5 text-popover-foreground shadow-xl"
      >
        <button
          v-for="fmt in ['mp4', 'gif'] as const"
          :key="fmt"
          type="button"
          class="h-7 rounded-md px-2.5 whitespace-nowrap hover:bg-accent"
          :class="{
            'bg-primary font-medium text-primary-foreground hover:bg-primary': format === fmt,
          }"
          @click="
            emit('update:format', fmt);
            closeAll();
          "
        >
          {{ fmt.toUpperCase() }}
        </button>
      </div>
    </div>

    <div class="mx-0.5 h-4 w-px bg-border" />

    <!-- 声音配置 -->
    <div class="relative">
      <button
        type="button"
        :title="audioTooltip"
        class="inline-flex h-7 items-center gap-1 rounded-md border border-border bg-background px-2.5 hover:bg-accent"
        :class="[
          audioEnabled ? 'text-foreground' : 'text-muted-foreground',
          openMenu === 'sound' ? 'border-primary bg-accent font-medium text-foreground' : '',
        ]"
        @click.stop="toggleMenu('sound')"
      >
        <SpeakerSlash v-if="!audioEnabled" class="size-3.5 text-muted-foreground" />
        <Microphone
          v-else-if="microphone && !systemAudio"
          class="size-3.5 text-primary"
          weight="fill"
        />
        <SpeakerHigh v-else class="size-3.5 text-primary" weight="fill" />
        <span>声音</span>
        <CaretDown class="size-3" />
      </button>

      <div
        v-if="openMenu === 'sound'"
        :class="popPosClass"
        class="absolute right-0 z-40 flex items-center gap-2 rounded-xl border border-border bg-popover p-2 text-popover-foreground shadow-xl"
        @pointerdown.stop
      >
        <!-- 麦克风选择 -->
        <div class="relative flex items-center gap-1.5">
          <Microphone v-if="microphone" class="size-4 text-primary" />
          <MicrophoneSlash v-else class="size-4 text-destructive" />
          <button
            type="button"
            :disabled="format === 'gif'"
            class="inline-flex h-7 w-32 items-center justify-between gap-1 rounded-md border border-border bg-background px-2 text-foreground hover:bg-accent disabled:opacity-45"
            :class="{ 'border-primary': openSubMenu === 'mic' }"
            @click.stop="openSubMenu = openSubMenu === 'mic' ? '' : 'mic'"
          >
            <span class="truncate">{{ activeMicLabel }}</span>
            <CaretDown class="size-3 shrink-0" />
          </button>

          <div
            v-if="openSubMenu === 'mic'"
            :class="subPopPosClass"
            class="absolute left-0 z-50 flex w-56 flex-col gap-0.5 rounded-xl border border-border bg-popover p-1.5 text-popover-foreground shadow-2xl"
          >
            <button
              v-for="(dev, idx) in micDevices"
              :key="dev.id"
              type="button"
              class="flex h-7.5 items-center justify-between gap-2 rounded-md px-2.5 text-left hover:bg-accent"
              :class="{
                'bg-accent font-medium text-foreground':
                  microphone &&
                  (microphoneDeviceId === dev.id || (!microphoneDeviceId && idx === 0)),
              }"
              @click="
                emit('update:microphone', true, dev.id);
                openSubMenu = '';
              "
            >
              <span class="truncate">{{ dev.name }}</span>
              <Check
                v-if="
                  microphone &&
                  (microphoneDeviceId === dev.id || (!microphoneDeviceId && idx === 0))
                "
                class="size-3.5 shrink-0"
              />
            </button>
            <button
              v-if="micDevices.length === 0"
              type="button"
              class="flex h-7.5 items-center justify-between gap-2 rounded-md px-2.5 text-left hover:bg-accent"
              :class="{ 'bg-accent font-medium text-foreground': microphone }"
              @click="
                emit('update:microphone', true, null);
                openSubMenu = '';
              "
            >
              <span>默认麦克风</span>
              <Check v-if="microphone" class="size-3.5 shrink-0" />
            </button>
            <button
              type="button"
              class="flex h-7.5 items-center justify-between gap-2 rounded-md px-2.5 text-left hover:bg-accent"
              :class="{ 'bg-accent font-medium text-foreground': !microphone }"
              @click="
                emit('update:microphone', false, null);
                openSubMenu = '';
              "
            >
              <span>禁用</span>
              <Check v-if="!microphone" class="size-3.5 shrink-0" />
            </button>
          </div>
        </div>

        <div class="h-4 w-px bg-border" />

        <!-- 系统声音选择 -->
        <div class="relative flex items-center gap-1.5">
          <SpeakerHigh v-if="systemAudio" class="size-4 text-primary" />
          <SpeakerSlash v-else class="size-4 text-muted-foreground" />
          <button
            type="button"
            :disabled="format === 'gif'"
            class="inline-flex h-7 w-32 items-center justify-between gap-1 rounded-md border border-border bg-background px-2 text-foreground hover:bg-accent disabled:opacity-45"
            :class="{ 'border-primary': openSubMenu === 'sys' }"
            @click.stop="openSubMenu = openSubMenu === 'sys' ? '' : 'sys'"
          >
            <span class="truncate">{{ systemAudio ? "录制系统声音" : "不录制系统声音" }}</span>
            <CaretDown class="size-3 shrink-0" />
          </button>

          <div
            v-if="openSubMenu === 'sys'"
            :class="subPopPosClass"
            class="absolute right-0 z-50 flex w-44 flex-col gap-0.5 rounded-xl border border-border bg-popover p-1.5 text-popover-foreground shadow-2xl"
          >
            <button
              type="button"
              class="flex h-7.5 items-center justify-between gap-2 rounded-md px-2.5 text-left hover:bg-accent"
              :class="{ 'bg-accent font-medium text-foreground': systemAudio }"
              @click="
                emit('update:systemAudio', true);
                openSubMenu = '';
              "
            >
              <span>录制系统声音</span>
              <Check v-if="systemAudio" class="size-3.5 shrink-0" />
            </button>
            <button
              type="button"
              class="flex h-7.5 items-center justify-between gap-2 rounded-md px-2.5 text-left hover:bg-accent"
              :class="{ 'bg-accent font-medium text-foreground': !systemAudio }"
              @click="
                emit('update:systemAudio', false);
                openSubMenu = '';
              "
            >
              <span>不录制系统声音</span>
              <Check v-if="!systemAudio" class="size-3.5 shrink-0" />
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- 光标开关 -->
    <button
      type="button"
      title="录制鼠标光标"
      class="inline-flex size-7 items-center justify-center rounded-md border transition"
      :class="
        includeCursor
          ? 'border-primary bg-primary text-primary-foreground'
          : 'border-border bg-background text-muted-foreground hover:bg-accent'
      "
      @click="emit('update:includeCursor', !includeCursor)"
    >
      <Cursor class="size-3.5" />
    </button>

    <div class="mx-0.5 h-4 w-px bg-border" />

    <button
      type="button"
      class="inline-flex h-7.5 items-center gap-1.5 rounded-lg bg-primary px-3 font-medium text-primary-foreground hover:opacity-90"
      @click="emit('start')"
    >
      <Record class="size-3.5" />
      <span>开始录制</span>
    </button>

    <button
      type="button"
      title="取消"
      class="inline-flex size-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground"
      @click="emit('cancel')"
    >
      <X class="size-4" />
    </button>
  </div>
</template>
