const IMAGE_EXTENSIONS = new Set([
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "bmp",
  "ico",
  "tif",
  "tiff",
  "avif",
]);

/** 根据文件扩展名判断能否生成图片预览。 */
export function isImagePath(path: string): boolean {
  const clean = path.split(/[?#]/)[0] ?? "";
  const dot = clean.lastIndexOf(".");
  if (dot < 0) {
    return false;
  }
  return IMAGE_EXTENSIONS.has(clean.slice(dot + 1).toLowerCase());
}

export function imageMimeType(path: string): string {
  const extension = path.split(".").pop()?.toLowerCase();
  return (
    (
      {
        jpg: "image/jpeg",
        jpeg: "image/jpeg",
        webp: "image/webp",
        gif: "image/gif",
        bmp: "image/bmp",
        ico: "image/x-icon",
        tif: "image/tiff",
        tiff: "image/tiff",
        avif: "image/avif",
      } as Record<string, string>
    )[extension ?? ""] ?? "image/png"
  );
}
