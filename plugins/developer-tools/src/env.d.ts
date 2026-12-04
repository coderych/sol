declare module "*.vue" {
  import type { DefineComponent } from "vue";
  const component: DefineComponent<object, object, unknown>;
  export default component;
}

declare const __PLUGIN_VERSION__: string;

declare module "*.svg?raw" {
  const content: string;
  export default content;
}
