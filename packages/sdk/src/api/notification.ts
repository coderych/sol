import type { CallOptions } from "@sol/core";
import { call } from "../core/bridge.js";

export interface NotificationAPI {
  show(notification: { title: string; body: string }, options?: CallOptions): Promise<void>;
}

export const notification: NotificationAPI = {
  show: (notification, options) => call("notification.show", { notification }, options),
};
