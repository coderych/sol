import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";

const execute = promisify(execFile);
interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}
export interface NativeMenuItem {
  text: string;
  separator: boolean;
  enabled: boolean;
  checked: boolean;
  children: NativeMenuItem[];
}
export async function inspectNativeMenu(pid: number, screenshot?: string) {
  const { stdout } = await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-File",
      fileURLToPath(new URL("../../fixtures/native-menu.ps1", import.meta.url)),
      String(pid),
      "inspect",
      ...(screenshot ? [screenshot] : []),
    ],
    { windowsHide: true, timeout: 15_000, encoding: "utf8" },
  );
  return JSON.parse(stdout) as {
    menus: { bounds: Rect; ownerBounds: Rect; items: NativeMenuItem[] }[];
  };
}
export async function nativeMenuAction(
  pid: number,
  action: "place" | "escape" | "outside" | "external",
) {
  const { stdout } = await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-File",
      fileURLToPath(new URL("../../fixtures/native-menu.ps1", import.meta.url)),
      String(pid),
      action,
    ],
    { windowsHide: true, timeout: 15_000, encoding: "utf8" },
  );
  return stdout.trim() ? JSON.parse(stdout) : null;
}
export async function selectNativeMenu(pid: number, item: string) {
  await execute(
    "powershell.exe",
    [
      "-NoProfile",
      "-File",
      fileURLToPath(new URL("../../fixtures/select-menu.ps1", import.meta.url)),
      String(pid),
      item,
    ],
    { windowsHide: true, timeout: 15_000 },
  );
}
