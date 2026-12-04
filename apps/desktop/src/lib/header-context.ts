import { inject, onScopeDispose, provide, type ComputedRef, type InjectionKey } from "vue";
import type { ChromeMode, HeaderKeyEvent } from "@sol/core";

export interface HeaderContext {
  name: string;
  iconUrl: string | null;
  contextLabel?: string;
  title?: string;
  alwaysOnTop?: boolean;
  presentation: "embedded" | "detached";
  chrome?: ChromeMode;
  safeAreaLeft?: number;
  subInput: { value: string; placeholder: string } | null;
  actions: Array<{ id: string; label: string; icon: string }>;
  development?: boolean;
}

interface HeaderController {
  context: ComputedRef<HeaderContext>;
  action: (id: string) => void;
  subInput: (value: string, submit: boolean) => void;
  navigate?: (direction: "up" | "down" | "left" | "right") => void;
  keydown?: (event: HeaderKeyEvent) => void;
}

const headerKey: InjectionKey<HeaderController> = Symbol("header-context");

/** 页面只注册自身的上下文；Vue 作用域结束后释放控制器回调。 */
export function registerHeaderContext(controller: HeaderController): void {
  let active = true;
  provide(headerKey, {
    context: controller.context,
    action: (id) => {
      if (active) controller.action(id);
    },
    subInput: (value, submit) => {
      if (active) controller.subInput(value, submit);
    },
    navigate: controller.navigate
      ? (direction) => {
          if (active) controller.navigate?.(direction);
        }
      : undefined,
    keydown: controller.keydown
      ? (event) => {
          if (active) controller.keydown?.(event);
        }
      : undefined,
  });
  onScopeDispose(() => {
    active = false;
  });
}

export function useHeaderContext(): HeaderController | null {
  return inject(headerKey, null);
}
