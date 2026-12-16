import type { CallOptions, PathItem, sol } from "@sol/sdk";

export function copyScreenshots(
  clipboard: Pick<typeof sol.clipboard, "writeImage" | "writePaths">,
  ids: string[],
  options: CallOptions,
) {
  if (ids.length === 1) return clipboard.writeImage(ids[0]!, options);
  const files = ids.map((snapshotAssetId, index): PathItem => ({
    kind: "file",
    name: `Sol-${String(index + 1).padStart(3, "0")}.png`,
    pathToken: "",
    displayPath: "",
    availability: "available",
    snapshotAssetId,
  }));
  return clipboard.writePaths(files, options);
}
