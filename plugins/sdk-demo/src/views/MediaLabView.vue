<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";
import { sol, type CaptureSelection, type CaptureSource, type Color } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { busy, sharedState, runStep, invocationOptions } = useLabRuntime();

const sources = ref<CaptureSource[]>([]);
const selection = ref<CaptureSelection | null>(null);
const previewUrl = ref("");
const releaseUrl = ref<(() => void) | null>(null);
const pickedColor = ref<Color | null>(null);
const iconUrl = ref("");
const iconAssetId = ref("");
const releaseIconUrl = ref<(() => void) | null>(null);
const fileTypeIconName = ref("example.ts");

function releaseIconResource() {
  releaseIconUrl.value?.();
  releaseIconUrl.value = null;
  if (iconAssetId.value) {
    const id = iconAssetId.value;
    iconAssetId.value = "";
    void sol.assets.release(id).catch(() => {});
  }
}

function replaceImageAsset(nextAssetId: string) {
  const prev = sharedState.imageAssetId;
  sharedState.imageAssetId = nextAssetId;
  if (prev && prev !== nextAssetId) {
    void sol.assets.release(prev).catch(() => {});
  }
}

onBeforeUnmount(() => {
  releaseUrl.value?.();
  releaseIconResource();
});

async function loadImagePreview(assetId: string) {
  releaseUrl.value?.();
  const handle = await sol.assets.getUrl(assetId);
  previewUrl.value = handle.url;
  releaseUrl.value = handle.release;
}

const enumerateSources = () =>
  runStep("screen.sources", "枚举屏幕与窗口源", async () => {
    const list = await sol.screen.sources();
    sources.value = list;
    return list;
  });

const capturePrimary = () =>
  runStep("screen.capture", "选取主源并截取图像", async () => {
    const list = sources.value.length ? sources.value : await sol.screen.sources();
    sources.value = list;
    const first = list[0];
    if (!first) return { empty: true };
    const sel = await sol.screen.createSelection(
      {
        sourceId: first.id,
        mode: "region",
        rect: {
          x: first.bounds.x,
          y: first.bounds.y,
          width: Math.min(480, first.bounds.width),
          height: Math.min(300, first.bounds.height),
        },
      },
      invocationOptions(),
    );
    selection.value = sel;
    const img = await sol.screen.capture({ selection: sel }, invocationOptions());
    replaceImageAsset(img.assetId);
    await loadImagePreview(img.assetId);
    return img;
  });

const createTestImage = () =>
  runStep("assets.createImage", "生成 120×80 测试图像", async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 120;
    canvas.height = 80;
    const ctx = canvas.getContext("2d")!;
    const grad = ctx.createLinearGradient(0, 0, 120, 80);
    grad.addColorStop(0, "#3b82f6");
    grad.addColorStop(0.5, "#10b981");
    grad.addColorStop(1, "#f59e0b");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 120, 80);
    const blob = await new Promise<Blob>((resolve) =>
      canvas.toBlob((b) => resolve(b!), "image/png"),
    );
    const bytes = new Uint8Array(await blob.arrayBuffer());
    const created = await sol.assets.createImage({ bytes, mimeType: "image/png" });
    replaceImageAsset(created.assetId);
    await loadImagePreview(created.assetId);
    return created;
  });

const handlePickColorClick = (event: MouseEvent) => {
  const img = event.currentTarget as HTMLImageElement;
  if (!sharedState.imageAssetId || !img.naturalWidth) return;
  const rect = img.getBoundingClientRect();
  const x = Math.floor(((event.clientX - rect.left) / rect.width) * img.naturalWidth);
  const y = Math.floor(((event.clientY - rect.top) / rect.height) * img.naturalHeight);
  void runStep("screen.pickColor", `取色 (${x}, ${y})`, async () => {
    const color = await sol.screen.pickColor(
      sharedState.imageAssetId,
      { x, y },
      invocationOptions(),
    );
    pickedColor.value = color;
    return color;
  });
};

const inspectDisplays = () =>
  runStep("screen.getDisplays", "检查多显示器与 DPI 换算", async () => {
    const displays = await sol.screen.getDisplays();
    const primary = await sol.screen.getPrimaryDisplay();
    const cursor = await sol.screen.getCursorPoint();
    const nearest = await sol.screen.getDisplayNearestPoint(cursor);
    const matching = await sol.screen.getDisplayMatching(primary.bounds);
    const dipPt = await sol.screen.screenToDipPoint(cursor);
    const scrPt = await sol.screen.dipToScreenPoint(dipPt);
    const dipRect = await sol.screen.screenToDipRect(primary.bounds);
    const scrRect = await sol.screen.dipToScreenRect(dipRect);
    return {
      displayCount: displays.length,
      primary: primary.name,
      nearest: nearest.name,
      matching: matching.name,
      cursor,
      dipPt,
      scrPt,
      dipRect,
      scrRect,
    };
  });

const startScroll = () =>
  runStep("screen.scroll.start", "开始滚动长截图", async () => {
    const sel =
      selection.value ??
      (await (async () => {
        const list = await sol.screen.sources();
        const first = list[0]!;
        return sol.screen.createSelection({
          sourceId: first.id,
          mode: "region",
          rect: { x: 0, y: 0, width: 400, height: 300 },
        });
      })());
    const state = await sol.screen.scroll.start(
      { selection: sel, mode: "manual", maxHeight: 2400 },
      invocationOptions(),
    );
    sharedState.scrollState = state;
    return state;
  });

const checkScroll = () =>
  runStep("screen.scroll.get", "查询长截图进度", async () => {
    const id = sharedState.scrollState?.taskId ?? "";
    const state = await sol.screen.scroll.get(id);
    sharedState.scrollState = state;
    return state;
  });

const finishScroll = () =>
  runStep("screen.scroll.finish", "完成长截图拼接", async () => {
    const id = sharedState.scrollState?.taskId ?? "";
    const img = await sol.screen.scroll.finish(id);
    replaceImageAsset(img.assetId);
    await loadImagePreview(img.assetId);
    return img;
  });

const cancelScroll = () =>
  runStep("screen.scroll.cancel", "取消长截图", () =>
    sol.screen.scroll.cancel(sharedState.scrollState?.taskId ?? ""),
  );

const listRecordDevices = () =>
  runStep("screen.record.devices", "枚举录制音源", () => sol.screen.record.devices());

const startRecord = () =>
  runStep("screen.record.start", "开始屏幕录制", async () => {
    const sel =
      selection.value ??
      (await (async () => {
        const list = await sol.screen.sources();
        const first = list[0]!;
        return sol.screen.createSelection({
          sourceId: first.id,
          mode: "region",
          rect: { x: 0, y: 0, width: 400, height: 300 },
        });
      })());
    const snap = await sol.screen.record.start(
      {
        selection: sel,
        format: "mp4",
        fps: 30,
        systemAudio: { enabled: false },
        microphone: { enabled: false },
        includeCursor: true,
      },
      invocationOptions(),
    );
    sharedState.recordSnapshot = snap;
    return snap;
  });

const currentRecord = () =>
  runStep("screen.record.getCurrent", "查询当前录制", async () => {
    const snap = await sol.screen.record.getCurrent();
    sharedState.recordSnapshot = snap;
    return snap;
  });

const stopRecord = () =>
  runStep("screen.record.stop", "停止录制", async () => {
    const res = await sol.screen.record.stop(sharedState.recordSnapshot?.taskId ?? "");
    sharedState.videoAssetId = res.asset.id;
    return res;
  });

const recordHistory = () =>
  runStep("screen.record.history", "查询录制历史", () => sol.screen.record.history());

const trimRecord = () =>
  runStep("screen.record.trim", "裁剪录制视频", () =>
    sol.screen.record.trim({
      assetId: sharedState.videoAssetId,
      segments: [{ startMs: 0, endMs: 1000 }],
    }),
  );

const deleteRecordHistory = () =>
  runStep("screen.record.deleteHistory", "删除录制历史", () =>
    sol.screen.record.deleteHistory(sharedState.recordSnapshot?.taskId ?? ""),
  );

const getRecordById = () =>
  runStep("screen.record.get", "按 ID 查询录制", () =>
    sol.screen.record.get(sharedState.recordSnapshot!.taskId),
  );
const pauseRecord = () =>
  runStep("screen.record.pause", "暂停录制", () =>
    sol.screen.record.pause(sharedState.recordSnapshot!.taskId),
  );
const resumeRecord = () =>
  runStep("screen.record.resume", "继续录制", () =>
    sol.screen.record.resume(sharedState.recordSnapshot!.taskId),
  );
const setRecordAudio = () =>
  runStep("screen.record.setAudio", "切换音轨", () =>
    sol.screen.record.setAudio(sharedState.recordSnapshot!.taskId, {
      systemAudio: { enabled: false },
    }),
  );
const setRecordAnnotations = () =>
  runStep("screen.record.setAnnotations", "更新录制标注", () =>
    sol.screen.record.setAnnotations(sharedState.recordSnapshot!.taskId, []),
  );
const setRecordSelection = () =>
  runStep("screen.record.setSelection", "调整录屏区域", () =>
    sol.screen.record.setSelection(sharedState.recordSnapshot!.taskId, selection.value!),
  );
const cancelRecord = () =>
  runStep("screen.record.cancel", "取消录制", () =>
    sol.screen.record.cancel(sharedState.recordSnapshot!.taskId),
  );

const inspectAsset = () =>
  runStep("assets.info", "查看图像资产信息", async () => {
    const info = await sol.assets.info(sharedState.imageAssetId);
    const bytes = await sol.assets.read(sharedState.imageAssetId);
    return { info, readBytes: bytes.byteLength };
  });

const editAssetMosaic = () =>
  runStep("assets.editImage", "图像局部马赛克", async () => {
    const edited = await sol.assets.editImage(sharedState.imageAssetId, {
      redactions: [{ rect: { x: 10, y: 10, width: 40, height: 30 }, mode: "mosaic", blockSize: 8 }],
    });
    replaceImageAsset(edited.assetId);
    await loadImagePreview(edited.assetId);
    return edited;
  });

const retainAndRelease = () =>
  runStep("assets.retain", "保留并释放资产引用", async () => {
    await sol.assets.retain(sharedState.imageAssetId);
    await sol.assets.release(sharedState.imageAssetId);
    return { retainedAndReleased: sharedState.imageAssetId };
  });

const exportAsset = () =>
  runStep("assets.export", "导出资产到文件", () =>
    sol.assets.export(sharedState.imageAssetId, { suggestedName: "sdk-demo.png", format: "png" }),
  );

const runOcr = () =>
  runStep("ocr.recognize", "识别图片文字", () =>
    sol.ocr.recognize(sharedState.imageAssetId, {}, invocationOptions()),
  );

const resolveFileIcon = () =>
  runStep("icons.resolve", "解析文件类型图标", async () => {
    const asset = await sol.icons.resolve({
      source: { kind: "file-type", name: fileTypeIconName.value },
      size: 32,
    });
    try {
      const urlHandle = await sol.assets.getUrl(asset.assetId);
      releaseIconResource();
      iconAssetId.value = asset.assetId;
      iconUrl.value = urlHandle.url;
      releaseIconUrl.value = urlHandle.release;
    } catch (cause) {
      void sol.assets.release(asset.assetId).catch(() => {});
      throw cause;
    }
    return asset;
  });
</script>

<template>
  <div class="flex flex-col gap-4 p-4">
    <div class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">
        1. 屏幕捕获与交互式画布取色 (screen.capture / pickColor)
      </h2>
      <div class="mb-2 flex flex-wrap items-center gap-2">
        <Button size="sm" :disabled="!!busy" @click="enumerateSources">枚举源</Button>
        <Button size="sm" :disabled="!!busy" @click="capturePrimary">截取主屏选区</Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="createTestImage">
          生成渐变测试图
        </Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="inspectDisplays">
          多屏与 DPI 换算
        </Button>
      </div>
      <div v-if="previewUrl" class="flex flex-wrap items-start gap-3">
        <img
          :src="previewUrl"
          alt="资产预览，点击取色"
          class="max-h-40 cursor-crosshair rounded border border-border"
          @click="handlePickColorClick"
        />
        <div class="text-xs">
          <p class="text-muted-foreground">
            点击左侧图片任意像素触发 <code class="font-mono">screen.pickColor</code>
          </p>
          <div v-if="pickedColor" class="mt-2 flex items-center gap-2">
            <span
              class="inline-block h-6 w-6 rounded border border-border"
              :style="{ backgroundColor: pickedColor.hex }"
            />
            <span class="font-mono">
              {{ pickedColor.hex }} (rgba {{ pickedColor.r }}, {{ pickedColor.g }},
              {{ pickedColor.b }})
            </span>
          </div>
        </div>
      </div>
    </div>

    <div class="grid grid-cols-1 gap-4 @lg/demo:grid-cols-2">
      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">2. 滚动长截图 & 屏幕录制 (scroll / record)</h2>
        <div class="mb-2 flex flex-wrap gap-1.5">
          <Button size="sm" variant="outline" :disabled="!!busy" @click="startScroll"
            >开始长截图</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="checkScroll"
            >查进度</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="finishScroll"
            >完成拼接</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="cancelScroll">取消</Button>
        </div>
        <div class="flex flex-wrap gap-1.5">
          <Button size="sm" variant="outline" :disabled="!!busy" @click="listRecordDevices"
            >音源</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="startRecord"
            >开始录屏</Button
          >
          <Button size="sm" variant="outline" :disabled="!!busy" @click="currentRecord"
            >状态</Button
          >
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="getRecordById"
          >
            按 ID 查
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="pauseRecord"
          >
            暂停
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="resumeRecord"
          >
            继续
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="setRecordAudio"
          >
            音轨
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="setRecordAnnotations"
          >
            标注
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot || !selection"
            @click="setRecordSelection"
          >
            改区
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="stopRecord"
          >
            停止
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="cancelRecord"
          >
            取消录制
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.videoAssetId"
            @click="trimRecord"
          >
            裁剪视频
          </Button>
          <Button size="sm" variant="outline" :disabled="!!busy" @click="recordHistory"
            >历史</Button
          >
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.recordSnapshot"
            @click="deleteRecordHistory"
          >
            删历史
          </Button>
        </div>
      </div>

      <div class="rounded-lg border border-border bg-card p-3">
        <h2 class="mb-2 text-sm font-semibold">
          3. 资产加工、OCR 与系统图标 (assets / ocr / icons)
        </h2>
        <div class="mb-2 flex flex-wrap gap-1.5">
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.imageAssetId"
            @click="inspectAsset"
          >
            资产信息与读取
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.imageAssetId"
            @click="editAssetMosaic"
          >
            马赛克编辑
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.imageAssetId"
            @click="retainAndRelease"
          >
            Retain/Release
          </Button>
          <Button
            size="sm"
            variant="outline"
            :disabled="!!busy || !sharedState.imageAssetId"
            @click="exportAsset"
          >
            导出文件
          </Button>
          <Button size="sm" :disabled="!!busy || !sharedState.imageAssetId" @click="runOcr">
            OCR 识别
          </Button>
        </div>
        <div class="flex items-center gap-2">
          <Input v-model="fileTypeIconName" class="h-8 text-xs" placeholder="扩展名如 example.ts" />
          <Button size="sm" variant="outline" :disabled="!!busy" @click="resolveFileIcon">
            解析图标
          </Button>
          <img v-if="iconUrl" :src="iconUrl" alt="解析的图标" class="h-7 w-7 rounded" />
        </div>
      </div>
    </div>
  </div>
</template>
