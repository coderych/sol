import type {
  CallOptions,
  ScheduleRequest,
  ScheduleTask,
  ScheduleTriggerEvent,
  Unsubscribe,
} from "@sol/core";
import { call, on } from "../core/bridge.js";

export interface ScheduleAPI {
  /** 请求创建定时任务；用户拒绝时返回 null。 */
  request(task: ScheduleRequest, options?: CallOptions): Promise<ScheduleTask | null>;
  list(options?: CallOptions): Promise<ScheduleTask[]>;
  remove(code: string, options?: CallOptions): Promise<boolean>;
  onTrigger(callback: (event: ScheduleTriggerEvent) => void): Unsubscribe;
}

export const schedule: ScheduleAPI = {
  request: (task, options) => call("schedule.request", { task }, options),
  list: (options) => call("schedule.list", {}, options),
  remove: (code, options) => call("schedule.remove", { code }, options),
  onTrigger: (callback) => on<ScheduleTriggerEvent>("schedule-trigger", callback),
};
