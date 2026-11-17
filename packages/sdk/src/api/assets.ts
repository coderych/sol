import type {
  CallOptions,
  ImageInput,
  AssetInfo,
  AssetUrl,
  ImageBytes,
  ImageEdit,
  ExportOptions,
  ExportResult,
} from "@sol/core";
import { call, callBinary } from "../core/bridge.js";
import { uiCall } from "../core/call.js";

export interface AssetsAPI {
  info(assetId: string, options?: CallOptions): Promise<AssetInfo>;
  read(assetId: string, options?: CallOptions): Promise<Uint8Array>;
  getUrl(assetId: string, options?: CallOptions): Promise<AssetUrl>;
  createImage(image: ImageBytes, options?: CallOptions): Promise<ImageInput>;
  editImage(assetId: string, edit: ImageEdit, options?: CallOptions): Promise<ImageInput>;
  retain(assetId: string): Promise<void>;
  release(assetId: string): Promise<void>;
  export(
    assetId: string,
    exportOptions: ExportOptions,
    options?: CallOptions,
  ): Promise<ExportResult>;
}

export const assets: AssetsAPI = {
  info: (assetId, options) => call("assets.info", { assetId }, options),
  read: (assetId, options) => callBinary("assets.read", { assetId }, new Uint8Array(), options),
  getUrl: async (assetId, options) => {
    const { url, token } = await uiCall<{ url: string; token: string }>(
      "assets.getUrl",
      { assetId },
      options,
    );
    let active = true;
    return {
      url,
      release: () => {
        if (active) {
          active = false;
          void call("assets.releaseUrl", { token }).catch(() => {});
        }
      },
    };
  },
  createImage: (image, options) =>
    callBinary("assets.createImage", { mimeType: image.mimeType }, image.bytes, options),
  editImage: (assetId, edit, options) => call("assets.editImage", { assetId, edit }, options),
  retain: (assetId) => call("assets.retain", { assetId }),
  release: (assetId) => call("assets.release", { assetId }),
  export: (assetId, exportOptions, options) =>
    call("assets.export", { assetId, options: exportOptions }, options),
};
