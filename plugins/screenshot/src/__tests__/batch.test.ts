import { expect, it, vi } from "vite-plus/test";
import { copyScreenshots } from "../lib/batch";

it("keeps one screenshot as a bitmap and writes multiple ordered PNGs in one call", async () => {
  const clipboard = { writeImage: vi.fn(), writePaths: vi.fn() };
  await copyScreenshots(clipboard, ["first"], {});
  expect(clipboard.writeImage).toHaveBeenCalledWith("first", {});
  expect(clipboard.writePaths).not.toHaveBeenCalled();
  await copyScreenshots(clipboard, ["first", "second"], {});
  expect(clipboard.writeImage).toHaveBeenCalledTimes(1);
  expect(clipboard.writePaths).toHaveBeenCalledTimes(1);
  expect(clipboard.writePaths).toHaveBeenCalledWith(
    [
      expect.objectContaining({ snapshotAssetId: "first", name: "Sol-001.png" }),
      expect.objectContaining({ snapshotAssetId: "second", name: "Sol-002.png" }),
    ],
    {},
  );
});
