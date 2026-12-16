<script setup lang="ts">
import { ref } from "vue";
import { sol, SolError } from "@sol/sdk";
import { Button, Input } from "@sol/ui";
import { useLabRuntime } from "../composables/use-lab-runtime";

const { context, busy, runStep } = useLabRuntime();
const resultText = ref("Child command completed successfully");

const completeCall = () =>
  runStep("commands.complete", "提交子调用完成结果", () => {
    const id = context.value?.invocationId;
    if (!id) throw new SolError("INVALID_CONTEXT", "当前没有活跃的 invocationId");
    return sol.commands.complete(id, { data: { message: resultText.value } });
  });

const failCall = () =>
  runStep("commands.fail", "提交子调用失败结果", () => {
    const id = context.value?.invocationId;
    if (!id) throw new SolError("INVALID_CONTEXT", "当前没有活跃的 invocationId");
    return sol.commands.fail(id, new SolError("PROVIDER_ERROR", resultText.value));
  });
</script>

<template>
  <div class="flex flex-col gap-3 p-4">
    <div class="rounded-lg border border-border bg-card p-4">
      <h2 class="mb-2 text-sm font-semibold">子调用结果回传演示 (commands.complete / fail)</h2>
      <p class="mb-3 text-xs text-muted-foreground">
        本窗口通常由父插件通过
        <code class="font-mono">sol.commands.open("{{ context?.commandId }}")</code>
        拉起，提交结果后将回传给调用方或结束当前会话。
      </p>
      <div class="flex items-center gap-2">
        <Input v-model="resultText" class="h-8 text-xs" placeholder="回传内容或错误消息" />
        <Button size="sm" :disabled="!!busy" @click="completeCall">提交完成</Button>
        <Button size="sm" variant="outline" :disabled="!!busy" @click="failCall">提交失败</Button>
      </div>
    </div>
  </div>
</template>
