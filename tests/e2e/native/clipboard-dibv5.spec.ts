import { execFile } from "node:child_process";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { expect, invoke, test } from "../support/native-host";

const execute = promisify(execFile);
const helper = fileURLToPath(new URL("../../fixtures/clipboard-dibv5.ps1", import.meta.url));

type Snapshot = {
  imagePath?: string | null;
  imageWidth?: number | null;
  imageHeight?: number | null;
};

test.use({ preserveClipboard: true });

test("仅声明 CF_DIBV5 的剪贴板图片仍可读取并进入历史", async ({ page }) => {
  await execute("powershell.exe", ["-NoProfile", "-Sta", "-NonInteractive", "-File", helper], {
    windowsHide: true,
    timeout: 15_000,
  });
  await page.waitForTimeout(300);
  const snapshot = await invoke<Snapshot>(page, "clipboard_read");
  expect(snapshot.imagePath).toBeTruthy();
  expect(snapshot).toMatchObject({ imageWidth: 2, imageHeight: 2 });
  await expect
    .poll(async () => {
      const latest = await invoke<Snapshot>(page, "clipboard_latest");
      return [latest.imageWidth, latest.imageHeight, Boolean(latest.imagePath)];
    })
    .toEqual([2, 2, true]);
});
