import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, test } from "./native-host";

const execute = promisify(execFile);

export async function checkWindowFrame(shell: Page, pid: number, name: string, selector: string) {
  const previous = await shell.evaluate(() => {
    const value = document.documentElement.style.getPropertyValue("--border");
    document.documentElement.style.setProperty("--border", "rgb(255 0 128)");
    return value;
  });
  try {
    const box = await shell.locator(selector).evaluate((element) => {
      const bounds = element.getBoundingClientRect();
      const style = getComputedStyle(element);
      return {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width,
        height: bounds.height,
        radius: parseFloat(style.borderTopLeftRadius),
        stroke: parseFloat(style.borderTopWidth),
        scale: devicePixelRatio,
      };
    });
    expect(box.stroke).toBeGreaterThan(0);
    const points: Array<{ name: string; x: number; y: number }> = [];
    const sample = (side: string, x: number, y: number) =>
      points.push({ name: side, x: Math.floor(x * box.scale), y: Math.floor(y * box.scale) });
    const right = box.x + box.width;
    const bottom = box.y + box.height;
    for (let fraction = 0.1; fraction < 1; fraction += 0.1) {
      const x = box.x + box.radius + (box.width - 2 * box.radius) * fraction;
      const y = box.y + box.radius + (box.height - 2 * box.radius) * fraction;
      sample("left", box.x + box.stroke / 2, y);
      sample("right", right - box.stroke / 2, y);
      sample("top", x, box.y + box.stroke / 2);
      sample("bottom", x, bottom - box.stroke / 2);
    }
    for (const angle of [15, 30, 45, 60, 75]) {
      const radius = box.radius - box.stroke / 2;
      const x = box.radius - radius * Math.cos((angle * Math.PI) / 180);
      const y = box.radius - radius * Math.sin((angle * Math.PI) / 180);
      sample(`top-left-${angle}`, box.x + x, box.y + y);
      sample(`top-right-${angle}`, right - x, box.y + y);
      sample(`bottom-left-${angle}`, box.x + x, bottom - y);
      sample(`bottom-right-${angle}`, right - x, bottom - y);
    }
    const capture = async (path: string) =>
      execute(
        "powershell.exe",
        [
          "-NoProfile",
          "-File",
          fileURLToPath(new URL("../../fixtures/plugin-window-region.ps1", import.meta.url)),
          String(pid),
          path,
        ],
        { windowsHide: true, timeout: 15_000 },
      );
    const path = test.info().outputPath(`${name}.png`);
    const regions = await capture(path);
    // Allow one physical pixel for rounding and curve antialiasing.
    const probe = await execute(
      "powershell.exe",
      [
        "-NoProfile",
        "-Command",
        `Add-Type -AssemblyName System.Drawing; $taskBitmap = [System.Drawing.Bitmap]::new('${path.replace(/'/g, "''")}'); try { $taskPoints = ConvertFrom-Json '${JSON.stringify(points)}'; $taskPixels = foreach ($taskPoint in $taskPoints) { $taskColor = $taskBitmap.GetPixel($taskPoint.x,$taskPoint.y); foreach ($taskDx in @(-1,0,1)) { foreach ($taskDy in @(-1,0,1)) { $taskX = [Math]::Max(0,[Math]::Min($taskBitmap.Width-1,$taskPoint.x+$taskDx)); $taskY = [Math]::Max(0,[Math]::Min($taskBitmap.Height-1,$taskPoint.y+$taskDy)); $taskNearby = $taskBitmap.GetPixel($taskX,$taskY); if ($taskNearby.R-$taskNearby.G -gt $taskColor.R-$taskColor.G) { $taskColor = $taskNearby } } }; @{ name = $taskPoint.name; red = $taskColor.R; green = $taskColor.G; blue = $taskColor.B } }; ConvertTo-Json -InputObject @{ width = $taskBitmap.Width; height = $taskBitmap.Height; pixels = @($taskPixels) } -Depth 5 -Compress } finally { $taskBitmap.Dispose() }`,
      ],
      { windowsHide: true, timeout: 15_000 },
    );
    const frame = JSON.parse(probe.stdout) as {
      width: number;
      height: number;
      pixels: Array<{ name: string; red: number; green: number; blue: number }>;
    };
    await test.info().attach(`${name}-geometry`, {
      body: JSON.stringify({ box, frame }, null, 2),
      contentType: "application/json",
    });
    expect(
      Math.abs(frame.width - (box.width + 2 * box.x) * box.scale),
      `${name}: 右边界`,
    ).toBeLessThan(0.75);
    expect(
      Math.abs(frame.height - (box.height + 2 * box.y) * box.scale),
      `${name}: 底边界`,
    ).toBeLessThan(0.75);
    for (const pixel of frame.pixels) {
      expect(pixel.red - pixel.green, `${name}: ${pixel.name} 边框完整`).toBeGreaterThan(100);
      expect(pixel.blue - pixel.green, `${name}: ${pixel.name} 诊断颜色`).toBeGreaterThan(40);
    }
    await shell.evaluate(
      (value) => document.documentElement.style.setProperty("--border", value),
      previous,
    );
    await capture(test.info().outputPath(`${name}-theme.png`));
    return JSON.parse(regions.stdout);
  } finally {
    await shell.evaluate(
      (value) => document.documentElement.style.setProperty("--border", value),
      previous,
    );
  }
}
