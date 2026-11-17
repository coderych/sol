import type { CallOptions, OcrResult, OcrOptions } from "@sol/core";
import { call } from "../core/bridge.js";

export interface OcrAPI {
  recognize(assetId: string, ocr?: OcrOptions, options?: CallOptions): Promise<OcrResult>;
}

export const ocr: OcrAPI = {
  recognize: (assetId, ocr, options) =>
    call("ocr.recognize", { assetId, options: ocr ?? {} }, options),
};
