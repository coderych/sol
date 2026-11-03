# Vue 3 与 TypeScript

宿主界面采用 Vue SFC 与 Composition API，原生访问通过宿主适配器。以下是技术片段，页面状态和包边界见 [07](../07-技术栈使用指南.md)。

## 生成工程与类型检查

Source: [Quick Start](https://vuejs.org/guide/quick-start.html)、[TypeScript](https://vuejs.org/guide/typescript/overview.html)

Vue 的 SFC 可在 script setup 中使用 TypeScript；Vite 的开发服务与构建默认只做转译，vue-tsc 才检查 Vue 模板和 TS 类型。Sol 通过 vp create 选择 Vue + TypeScript，禁止手写入口和配置替代脚手架。生成的应用若缺少类型检查依赖，在 apps/desktop 使用 vp 补齐：

```bash
vp add -D typescript vue-tsc @vue/tsconfig
vp run typecheck
```

typecheck 脚本在已有 package.json 中配置为 `vue-tsc -p tsconfig.app.json --noEmit`，文件名遵循实际生成结构。Vite 构建负责转译，不能替代模板类型检查。

## 声明 Props 与 Emits

Source: [TypeScript with Composition API](https://vuejs.org/guide/typescript/composition-api.html)

defineProps/defineEmits 可用类型参数描述组件输入和事件负载，DOM 事件则通过 target 类型收窄访问输入值。业务输入组件示例；共享基础控件继续通过 npx 执行 shadcn-vue add 生成：

```vue
<script setup lang="ts">
const props = defineProps<{ value: string }>();
const emit = defineEmits<{ change: [value: string] }>();

function onInput(event: Event) {
  emit("change", (event.target as HTMLInputElement).value);
}
</script>

<template>
  <input :value="props.value" aria-label="搜索" @input="onInput" />
</template>
```

## 管理异步查询

Source: [Watchers](https://vuejs.org/guide/essentials/watchers.html)

watch 只跟踪显式数据源；watchEffect 自动跟踪同步访问的响应式值，异步回调中 await 之后读取的值不会自动进入跟踪。Vue 3.5+ 的 onWatcherCleanup 必须同步注册；第三参数 onCleanup 绑定当前 watcher，适用范围不同。Sol 统一在 await 前注册清理，使旧 requestId 失效并请求取消；写结果、错误和 loading 前都核对请求身份，底层不支持取消时仍拒绝迟到结果。

加载、失败和成功但零结果分别呈现，失效选择不可执行；IME 组合期间不更新查询、Enter 不确认命令，组合完成后才触发搜索。这些是 Sol 的搜索交互约束，不由 watcher 自动保证。

## 清理订阅与缓存页面

Source: [Lifecycle](https://vuejs.org/guide/essentials/lifecycle.html)、[KeepAlive](https://vuejs.org/guide/built-ins/keep-alive.html)

KeepAlive 保留组件实例：离开时进入 deactivated，返回时 activated；首次挂载也触发 activated，最终卸载也触发 deactivated。不能只依赖 unmounted 暂停缓存页面的工作。Sol 卸载时解除事件、计时器和资源 URL，停用时按需暂停订阅；异步注册完成后页面若已退出，立即调用取消函数。恢复时读取最新快照，避免重复订阅；设置返回、胶囊清除、菜单关闭后恢复明确的焦点目标。
