<script setup lang="ts">
import { ref } from "vue";
import { sol } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { busy, sharedState, runStep, invocationOptions } = useLabRuntime();

const clipText = ref("Hello from Sol Clipboard Lab!");
const historyQuery = ref("");

const readClipboard = () => runStep("clipboard.read", "读取当前剪贴板", () => sol.clipboard.read());

const writeText = () =>
  runStep("clipboard.writeText", "写入纯文本到剪贴板", () =>
    sol.clipboard.writeText(clipText.value, invocationOptions()),
  );

const writeComposite = () =>
  runStep("clipboard.write", "写入复合富文本到剪贴板", () =>
    sol.clipboard.write(
      {
        primary: {
          kind: "text",
          text: clipText.value,
          html: `<p><strong>${clipText.value}</strong></p>`,
        },
        alternatives: [],
      },
      invocationOptions(),
    ),
  );

const writeImage = () =>
  runStep("clipboard.writeImage", "写入图片资产到剪贴板", () =>
    sol.clipboard.writeImage(sharedState.imageAssetId, invocationOptions()),
  );

const writePaths = () =>
  runStep("clipboard.writePaths", "写入文件路径到剪贴板", () =>
    sol.clipboard.writePaths(
      sharedState.selectedPaths.map((item) => ({
        kind: item.kind === "folder" ? "folder" : "file",
        pathToken: item.pathToken,
        name: item.name,
        displayPath: item.displayPath,
        availability: "available",
      })),
      invocationOptions(),
    ),
  );

const writeAsset = () =>
  runStep("clipboard.writeAsset", "写入通用资产文件到剪贴板", () =>
    sol.clipboard.writeAsset(
      sharedState.videoAssetId || sharedState.imageAssetId,
      undefined,
      invocationOptions(),
    ),
  );

const pasteText = () =>
  runStep("clipboard.pasteText", "直接回贴文本到原应用", () =>
    sol.clipboard.pasteText(clipText.value, invocationOptions()),
  );

const pasteImage = () =>
  runStep("clipboard.pasteImage", "直接回贴图片到原应用", () =>
    sol.clipboard.pasteImage(sharedState.imageAssetId, invocationOptions()),
  );

const listHistory = () =>
  runStep("clipboard.history.list", "查询剪贴板历史", async () => {
    const page = await sol.clipboard.history.list({
      query: historyQuery.value || undefined,
      limit: 12,
    });
    sharedState.historyItems = page.items;
    return page;
  });

const getHistoryItem = (id: string) =>
  runStep("clipboard.history.get", "读取历史项详情", () => sol.clipboard.history.get(id));

const togglePin = (id: string, pinned: boolean) =>
  runStep("clipboard.history.pin", pinned ? "取消置顶" : "置顶历史项", async () => {
    await sol.clipboard.history.pin(id, !pinned);
    await listHistory();
  });

const pasteHistory = (id: string) =>
  runStep("clipboard.paste", "从历史回贴", () => sol.clipboard.paste(id, invocationOptions()));

const removeHistory = (id: string) =>
  runStep("clipboard.history.remove", "删除历史项", async () => {
    await sol.clipboard.history.remove([id]);
    await listHistory();
  });
</script>

<template>
  <div class="flex flex-col gap-4 p-4">
    <div class="rounded-lg border border-border bg-card p-3">
      <h2 class="mb-2 text-sm font-semibold">1. 剪贴板多格式读写与无痕回贴 (clipboard.*)</h2>
      <div class="mb-2 flex items-center gap-2">
        <Input v-model="clipText" class="h-8 text-xs" placeholder="剪贴板测试文本" />
        <Button size="sm" :disabled="!!busy" @click="readClipboard">读取当前</Button>
      </div>
      <div class="flex flex-wrap gap-1.5">
        <Button size="sm" variant="outline" :disabled="!!busy" @click="writeText">writeText</Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="writeComposite">
          write (HTML+Text)
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !sharedState.imageAssetId"
          @click="writeImage"
        >
          writeImage
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || !sharedState.selectedPaths.length"
          @click="writePaths"
        >
          writePaths
        </Button>
        <Button
          size="sm"
          variant="outline"
          :disabled="!!busy || (!sharedState.videoAssetId && !sharedState.imageAssetId)"
          @click="writeAsset"
        >
          writeAsset
        </Button>
        <Button size="sm" :disabled="!!busy" @click="pasteText">pasteText</Button>
        <Button size="sm" :disabled="!!busy || !sharedState.imageAssetId" @click="pasteImage">
          pasteImage
        </Button>
      </div>
    </div>

    <div class="rounded-lg border border-border bg-card p-3">
      <div class="mb-2 flex items-center justify-between gap-2">
        <h2 class="text-sm font-semibold">2. 剪贴板历史管理器 (clipboard.history.*)</h2>
        <div class="flex items-center gap-2">
          <Input v-model="historyQuery" class="h-8 w-44 text-xs" placeholder="关键词过滤" />
          <Button size="sm" :disabled="!!busy" @click="listHistory">查询历史</Button>
        </div>
      </div>
      <div class="max-h-52 space-y-1.5 overflow-auto text-xs">
        <p v-if="!sharedState.historyItems.length" class="text-muted-foreground">
          点击「查询历史」加载最近记录
        </p>
        <div
          v-for="item in sharedState.historyItems"
          :key="item.id"
          class="flex items-center justify-between gap-2 rounded border border-border bg-background px-2.5 py-1.5"
        >
          <div class="min-w-0 flex-1">
            <div class="truncate font-medium">
              {{ item.pinned ? "📌 " : "" }}{{ item.preview || "(非文本条目)" }}
            </div>
            <div class="font-mono text-muted-foreground">
              {{ item.content.primary.kind }} · {{ item.id }}
            </div>
          </div>
          <div class="flex shrink-0 gap-1">
            <Button size="sm" variant="ghost" :disabled="!!busy" @click="getHistoryItem(item.id)">
              详情
            </Button>
            <Button
              size="sm"
              variant="ghost"
              :disabled="!!busy"
              @click="togglePin(item.id, item.pinned)"
            >
              {{ item.pinned ? "取消置顶" : "置顶" }}
            </Button>
            <Button size="sm" variant="outline" :disabled="!!busy" @click="pasteHistory(item.id)">
              回贴
            </Button>
            <Button size="sm" variant="ghost" :disabled="!!busy" @click="removeHistory(item.id)">
              删除
            </Button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
