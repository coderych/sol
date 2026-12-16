import type {
  SearchQueryContext,
  SearchSelectionContext,
  SearchSuggestion,
  Unsubscribe,
} from "@sol/core";
import { call, on } from "../core/bridge.js";
import { log } from "./log.js";

export interface SearchAPI {
  /**
   * 向宿主搜索框提供动态候选结果，并可选处理用户选中后的动作。
   * `onSelect` 返回 `true`（或未提供）时打开插件指令；返回 `false`/`undefined` 时仅执行回调不跳转。
   */
  onProvide(
    handler: (context: SearchQueryContext) => Promise<SearchSuggestion[]> | SearchSuggestion[],
    onSelect?: (context: SearchSelectionContext) => Promise<boolean | void> | boolean | void,
  ): Unsubscribe;
}

interface SearchQueryRequest extends SearchQueryContext {
  queryId: string;
}

interface SearchSelectRequest extends SearchSelectionContext {
  selectId: string;
}

export const search: SearchAPI = {
  onProvide(handler, onSelect) {
    const offQuery = on<SearchQueryRequest>("search-query", async (event) => {
      try {
        const suggestions = await handler({
          commandId: event.commandId,
          commandCode: event.commandCode,
          query: event.query,
          input: event.input,
        });
        await call("search.respond", {
          queryId: event.queryId,
          suggestions: Array.isArray(suggestions) ? suggestions : [],
        });
      } catch (error) {
        log.error("search.onProvide query handler failed", {
          commandId: event.commandId,
          error: error instanceof Error ? error.message : String(error),
        });
        await call("search.respond", {
          queryId: event.queryId,
          suggestions: [],
        }).catch(() => {});
      }
    });

    const offSelect = on<SearchSelectRequest>("search-select", async (event) => {
      let enter = true;
      if (onSelect) {
        try {
          const result = await onSelect({
            commandId: event.commandId,
            commandCode: event.commandCode,
            query: event.query,
            input: event.input,
            suggestion: event.suggestion,
          });
          enter = result === true;
        } catch (error) {
          log.error("search.onProvide select handler failed", {
            commandId: event.commandId,
            error: error instanceof Error ? error.message : String(error),
          });
          enter = false;
        }
      }
      await call("search.selectResult", {
        selectId: event.selectId,
        enter,
      }).catch(() => {});
    });

    return () => {
      offQuery();
      offSelect();
    };
  },
};
