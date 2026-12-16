import { describe, expect, it } from "vite-plus/test";
import type { ClipboardHistoryItem, PathItem } from "@sol/sdk";
import {
  formatAgo,
  formatBytes,
  formatStamp,
  historyAssetIds,
  historyQuery,
  imagePathsOf,
  iconKeyForName,
  imageExportName,
  imageTypeName,
  kindLabel,
  kindOf,
  kindsForFilter,
  matchesKind,
  matchesPinned,
  matchesTimeFilter,
  nextSelectionIndex,
  normalizeLimit,
  pasteFeedback,
  parseDateTimeRange,
  requestLimit,
  resolveTimeRange,
  shouldHideAfterPaste,
  summaryText,
  timeFilterCutoff,
} from "../lib/history.js";

const NOW = new Date(2026, 10, 20, 12, 0, 0).getTime();

function path(overrides: Partial<PathItem> = {}): PathItem {
  return {
    kind: overrides.kind ?? "file",
    pathToken: overrides.pathToken ?? "path-token",
    name: overrides.name ?? "file.txt",
    displayPath: overrides.displayPath ?? "C:\\Users\\Alice\\file.txt",
    availability: overrides.availability ?? "available",
    ...(overrides.snapshotAssetId ? { snapshotAssetId: overrides.snapshotAssetId } : {}),
    ...(overrides.error ? { error: overrides.error } : {}),
  };
}

function item(
  content: ClipboardHistoryItem["content"],
  overrides: Partial<ClipboardHistoryItem> = {},
): ClipboardHistoryItem {
  return {
    id: overrides.id ?? "item-1",
    content,
    preview: overrides.preview ?? "",
    createdAt: overrides.createdAt ?? NOW - 60_000,
    pinned: overrides.pinned ?? false,
    snapshotState: overrides.snapshotState ?? "ready",
    ...(overrides.lastUsedAt === undefined ? {} : { lastUsedAt: overrides.lastUsedAt }),
    ...(overrides.snapshotError === undefined ? {} : { snapshotError: overrides.snapshotError }),
  };
}

function textItem(text = "hello"): ClipboardHistoryItem {
  return item({ primary: { kind: "text", text }, alternatives: [] }, { preview: text });
}

function imageItem(width = 1200, height = 800): ClipboardHistoryItem {
  return item(
    {
      primary: {
        kind: "image",
        assetId: "asset-1",
        mimeType: "image/png",
        width,
        height,
      },
      alternatives: [],
    },
    { preview: "图片" },
  );
}

function pathsItem(items: PathItem[]): ClipboardHistoryItem {
  return item({ primary: { kind: "paths", items }, alternatives: [] });
}

describe("history item kinds", () => {
  it("sends kind and pinned filters to the history query", () => {
    expect(historyQuery(60, "image", true, " cat ")).toEqual({
      limit: 60,
      kinds: ["image"],
      pinnedOnly: true,
      query: "cat",
    });
    expect(historyQuery(60, "all", false, "")).toEqual({ limit: 60 });
  });
  it("detects text and image items", () => {
    expect(kindOf(textItem())).toBe("text");
    expect(kindOf(imageItem())).toBe("image");
  });

  it("detects file and folder path items from the primary payload", () => {
    expect(kindOf(pathsItem([path({ kind: "file" })]))).toBe("file");
    expect(kindOf(pathsItem([path({ kind: "folder" })]))).toBe("folder");
    expect(kindOf(pathsItem([path({ kind: "folder" }), path({ kind: "file" })]))).toBe("folder");
  });

  it("falls back to file for an empty path payload", () => {
    expect(kindOf(pathsItem([]))).toBe("file");
  });

  it("returns Chinese labels for every kind", () => {
    expect(kindLabel("text")).toBe("文本");
    expect(kindLabel("image")).toBe("图片");
    expect(kindLabel("file")).toBe("文件");
    expect(kindLabel("folder")).toBe("目录");
  });

  it("maps filters to history query kinds", () => {
    expect(kindsForFilter("all")).toBeUndefined();
    expect(kindsForFilter("text")).toEqual(["text"]);
    expect(kindsForFilter("image")).toEqual(["image"]);
    expect(kindsForFilter("file")).toEqual(["file"]);
    expect(kindsForFilter("folder")).toEqual(["folder"]);
    expect(kindsForFilter("file")).not.toBe(kindsForFilter("file"));
  });
});

describe("history asset grants", () => {
  it("collects image and snapshot assets from primary and alternatives", () => {
    const history = item({
      primary: {
        kind: "image",
        assetId: "image-1",
        mimeType: "image/png",
        width: 10,
        height: 10,
      },
      alternatives: [
        {
          kind: "paths",
          items: [path({ snapshotAssetId: "snap-1" }), path({ snapshotAssetId: "snap-2" })],
        },
        { kind: "text", text: "ignored" },
      ],
    });
    expect(historyAssetIds(history)).toEqual(["image-1", "snap-1", "snap-2"]);
  });

  it("deduplicates shared assets and skips folders without snapshots", () => {
    const history = item({
      primary: {
        kind: "paths",
        items: [path({ kind: "folder" }), path({ snapshotAssetId: "snap-1" })],
      },
      alternatives: [
        { kind: "image", assetId: "snap-1", mimeType: "image/png", width: 1, height: 1 },
      ],
    });
    expect(historyAssetIds(history)).toEqual(["snap-1"]);
  });
});

describe("nextSelectionIndex", () => {
  it("clamps at both ends instead of wrapping", () => {
    expect(nextSelectionIndex(0, -1, 5)).toBe(0);
    expect(nextSelectionIndex(4, 1, 5)).toBe(4);
    expect(nextSelectionIndex(2, -1, 5)).toBe(1);
    expect(nextSelectionIndex(2, 1, 5)).toBe(3);
  });

  it("starts at the first item when nothing is selected", () => {
    expect(nextSelectionIndex(-1, 1, 5)).toBe(0);
    expect(nextSelectionIndex(-1, -1, 5)).toBe(0);
  });

  it("returns no index for an empty list", () => {
    expect(nextSelectionIndex(-1, 1, 0)).toBe(-1);
  });
});

describe("imageExportName", () => {
  it("builds a timestamped name with the source extension", () => {
    const createdAt = new Date(2026, 10, 21, 17, 59, 5).getTime();
    expect(imageExportName(createdAt, "image/jpeg")).toBe("剪贴板图片-20261121-175905.jpg");
    expect(imageExportName(createdAt, "image/png")).toBe("剪贴板图片-20261121-175905.png");
  });

  it("falls back to png for unknown image mime types", () => {
    const createdAt = new Date(2026, 0, 2, 3, 4, 5).getTime();
    expect(imageExportName(createdAt, "image/avif")).toBe("剪贴板图片-20260102-030405.png");
  });
});

describe("summaryText", () => {
  it("collapses text previews to one line", () => {
    expect(
      summaryText(
        item(
          { primary: { kind: "text", text: "ignored" }, alternatives: [] },
          { preview: "第一行\n  第二行\t结尾" },
        ),
      ),
    ).toBe("第一行 第二行 结尾");
  });

  it("falls back to the primary text when the preview is empty", () => {
    expect(
      summaryText(
        item(
          { primary: { kind: "text", text: "来自正文\n的文本" }, alternatives: [] },
          { preview: "" },
        ),
      ),
    ).toBe("来自正文 的文本");
  });

  it("uses a placeholder for empty text", () => {
    expect(summaryText(textItem(""))).toBe("空文本");
  });

  it("summarizes image dimensions", () => {
    expect(summaryText(imageItem(1920, 1080))).toBe("1920 × 1080");
    expect(summaryText(imageItem(0, 0))).toBe("图片");
  });

  it("summarizes multiple images and preserves their order", () => {
    const history = imageItem();
    history.content.alternatives.push({
      kind: "paths",
      items: [path({ name: "first.png" }), path({ name: "second.png" })],
    });
    expect(summaryText(history)).toBe("2 张图片");
    expect(imagePathsOf(history).map((entry) => entry.name)).toEqual(["first.png", "second.png"]);
    expect(imagePathsOf(pathsItem([path()]))).toEqual([]);
  });

  it("summarizes path counts", () => {
    expect(summaryText(pathsItem([path({ kind: "file" }), path({ kind: "file" })]))).toBe(
      "2 个文件",
    );
    expect(summaryText(pathsItem([path({ kind: "folder" }), path({ kind: "folder" })]))).toBe(
      "2 个目录",
    );
    expect(summaryText(pathsItem([path({ kind: "file" }), path({ kind: "folder" })]))).toBe(
      "2 个项目",
    );
    expect(summaryText(pathsItem([]))).toBe("0 个项目");
  });
});

describe("formatAgo", () => {
  it("labels the last minute as just now", () => {
    expect(formatAgo(NOW - 1_000, NOW)).toBe("刚刚");
    expect(formatAgo(NOW - 59_000, NOW)).toBe("刚刚");
    expect(formatAgo(NOW + 10_000, NOW)).toBe("刚刚");
  });

  it("formats minutes and hours", () => {
    expect(formatAgo(NOW - 60_000, NOW)).toBe("1 分钟前");
    expect(formatAgo(NOW - 5 * 60_000, NOW)).toBe("5 分钟前");
    expect(formatAgo(NOW - 59 * 60_000, NOW)).toBe("59 分钟前");
    expect(formatAgo(NOW - 60 * 60_000, NOW)).toBe("1 小时前");
    expect(formatAgo(NOW - 23 * 60 * 60_000, NOW)).toBe("23 小时前");
  });

  it("formats days within a week", () => {
    expect(formatAgo(NOW - 24 * 60 * 60_000, NOW)).toBe("1 天前");
    expect(formatAgo(NOW - 3 * 24 * 60 * 60_000, NOW)).toBe("3 天前");
    expect(formatAgo(NOW - 6 * 24 * 60 * 60_000, NOW)).toBe("6 天前");
  });

  it("formats older entries as a date", () => {
    const older = new Date(2026, 0, 2, 10, 30).getTime();
    const later = new Date(2026, 5, 1, 9, 0).getTime();
    expect(formatAgo(older, later)).toBe("2026-01-02");
  });

  it("returns an empty string for invalid timestamps", () => {
    expect(formatAgo(Number.NaN, NOW)).toBe("");
    expect(formatAgo(NOW, Number.NaN)).toBe("");
  });
});

describe("filter matching helpers", () => {
  it("matches kind filters", () => {
    const image = imageItem();
    expect(matchesKind(image, "all")).toBe(true);
    expect(matchesKind(image, "image")).toBe(true);
    expect(matchesKind(image, "text")).toBe(false);
    expect(matchesKind(pathsItem([path({ kind: "folder" })]), "folder")).toBe(true);
    expect(matchesKind(pathsItem([path({ kind: "folder" })]), "file")).toBe(false);
  });

  it("matches pinned-only filtering", () => {
    const pinned = item(
      { primary: { kind: "text", text: "pinned" }, alternatives: [] },
      { pinned: true },
    );
    expect(matchesPinned(pinned, true)).toBe(true);
    expect(matchesPinned(textItem(), true)).toBe(false);
    expect(matchesPinned(textItem(), false)).toBe(true);
  });
});

describe("history limits", () => {
  it("normalizes invalid values to the default", () => {
    expect(normalizeLimit(undefined)).toBe(60);
    expect(normalizeLimit("80")).toBe(60);
    expect(normalizeLimit(Number.NaN)).toBe(60);
    expect(normalizeLimit(Number.POSITIVE_INFINITY)).toBe(60);
  });

  it("clamps settings to the manifest range", () => {
    expect(normalizeLimit(5)).toBe(10);
    expect(normalizeLimit(10)).toBe(10);
    expect(normalizeLimit(120)).toBe(120);
    expect(normalizeLimit(500)).toBe(200);
    expect(normalizeLimit(59.9)).toBe(59);
  });

  it("keeps each host request within the page size cap", () => {
    expect(requestLimit(60)).toBe(60);
    expect(requestLimit(5)).toBe(10);
    expect(requestLimit(200)).toBe(100);
    expect(requestLimit(Number.NaN)).toBe(60);
  });
});

describe("file metadata formatting", () => {
  it("formats byte sizes for files and images", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1024)).toBe("1 KB");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(5 * 1024 * 1024)).toBe("5 MB");
    expect(formatBytes(3.4 * 1024 * 1024)).toBe("3.4 MB");
    expect(formatBytes(1024 * 1024 * 1024)).toBe("1 GB");
  });

  it("returns an empty string for missing or invalid sizes", () => {
    expect(formatBytes(undefined)).toBe("");
    expect(formatBytes(Number.NaN)).toBe("");
    expect(formatBytes(-1)).toBe("");
  });

  it("formats absolute modified timestamps", () => {
    const value = new Date(2026, 10, 20, 9, 5).getTime();
    expect(formatStamp(value)).toBe("2026-11-20 09:05");
    expect(formatStamp(undefined)).toBe("");
    expect(formatStamp(Number.NaN)).toBe("");
  });

  it("hides after a successful paste unless the window is pinned", () => {
    expect(shouldHideAfterPaste({ pasted: true, clipboardRestored: false }, false)).toBe(true);
    expect(shouldHideAfterPaste({ pasted: true, clipboardRestored: true }, false)).toBe(true);
    expect(shouldHideAfterPaste({ pasted: true, clipboardRestored: false }, true)).toBe(false);
    expect(shouldHideAfterPaste({ pasted: false, clipboardRestored: false }, false)).toBe(false);
  });

  it("hides after copying when no paste target is available", () => {
    expect(shouldHideAfterPaste({ pasted: false, clipboardRestored: true }, false)).toBe(true);
    expect(shouldHideAfterPaste({ pasted: false, clipboardRestored: true }, true)).toBe(false);
  });

  it("keeps the window when an automatic paste actually fails", () => {
    expect(
      shouldHideAfterPaste(
        { pasted: false, clipboardRestored: true, reason: "目标窗口不可用" },
        false,
      ),
    ).toBe(false);
  });

  it("uses a quiet success toast when no paste target is available", () => {
    expect(pasteFeedback({ pasted: false, clipboardRestored: true })).toEqual({
      message: "已复制到剪贴板",
      tone: "success",
    });
  });

  it("removes technical error codes from paste feedback", () => {
    expect(
      pasteFeedback({
        pasted: false,
        clipboardRestored: true,
        reason: "TARGET_UNAVAILABLE: 目标窗口暂时不可用",
      }),
    ).toEqual({
      message: "目标窗口暂时不可用。内容已复制，可直接手动粘贴。",
      tone: "error",
    });
  });

  it("derives system icon keys and image type names", () => {
    expect(iconKeyForName("report.PDF")).toBe("type:pdf");
    expect(iconKeyForName("C:\\temp\\archive.tar.gz")).toBe("type:gz");
    expect(iconKeyForName("README")).toBe("type:generic");
    expect(iconKeyForName("folder\\")).toBe("type:generic");
    expect(imageTypeName("image/jpeg")).toBe("image.jpg");
    expect(imageTypeName("image/avif")).toBe("image.png");
  });

  it("filters items by time range", () => {
    const startOfToday = new Date(2026, 10, 20, 0, 0, 0).getTime();
    expect(timeFilterCutoff("all", NOW)).toBeNull();
    expect(timeFilterCutoff("today", NOW)).toBe(startOfToday);

    const recentItem = item(
      { primary: { kind: "text", text: "recent" }, alternatives: [] },
      { createdAt: NOW - 30 * 60_000 },
    );
    const todayEarlier = item(
      { primary: { kind: "text", text: "today" }, alternatives: [] },
      { createdAt: startOfToday + 60_000 },
    );
    const threeDaysAgo = item(
      { primary: { kind: "text", text: "3d" }, alternatives: [] },
      { createdAt: NOW - 3 * 24 * 60 * 60_000 },
    );
    const twentyDaysAgo = item(
      { primary: { kind: "text", text: "20d" }, alternatives: [] },
      { createdAt: NOW - 20 * 24 * 60 * 60_000 },
    );
    const oldItem = item(
      { primary: { kind: "text", text: "old" }, alternatives: [] },
      { createdAt: NOW - 45 * 24 * 60 * 60_000 },
    );

    expect(matchesTimeFilter(oldItem, "all", NOW)).toBe(true);
    expect(matchesTimeFilter(recentItem, "1h", NOW)).toBe(true);
    expect(matchesTimeFilter(todayEarlier, "1h", NOW)).toBe(false);
    expect(matchesTimeFilter(todayEarlier, "today", NOW)).toBe(true);
    expect(matchesTimeFilter(threeDaysAgo, "today", NOW)).toBe(false);
    expect(matchesTimeFilter(threeDaysAgo, "7d", NOW)).toBe(true);
    expect(matchesTimeFilter(twentyDaysAgo, "7d", NOW)).toBe(false);
    expect(matchesTimeFilter(twentyDaysAgo, "30d", NOW)).toBe(true);
    expect(matchesTimeFilter(oldItem, "30d", NOW)).toBe(false);

    const yesterdayRange = resolveTimeRange("yesterday", undefined, NOW);
    const yesterdayItem = item(
      { primary: { kind: "text", text: "yesterday" }, alternatives: [] },
      { createdAt: startOfToday - 3600_000 },
    );
    expect(matchesTimeFilter(yesterdayItem, "yesterday", NOW)).toBe(true);
    expect(matchesTimeFilter(todayEarlier, "yesterday", NOW)).toBe(false);
    expect(yesterdayRange.end).toBe(startOfToday - 1);

    const customRange = parseDateTimeRange("2026-11-17", "09:00", "2026-11-17", "18:00");
    const inCustom = item(
      { primary: { kind: "text", text: "in-custom" }, alternatives: [] },
      { createdAt: new Date(2026, 10, 17, 12, 0, 0).getTime() },
    );
    expect(matchesTimeFilter(inCustom, "custom", NOW, customRange)).toBe(true);
    expect(matchesTimeFilter(todayEarlier, "custom", NOW, customRange)).toBe(false);
  });
});
