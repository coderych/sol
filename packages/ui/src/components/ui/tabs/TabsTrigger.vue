<script setup lang="ts">
import type { TabsTriggerProps } from "reka-ui";
import type { HTMLAttributes } from "vue";
import { reactiveOmit } from "@vueuse/core";
import { cn } from "cn";
import { TabsTrigger, useForwardProps } from "reka-ui";

const props = defineProps<TabsTriggerProps & { class?: HTMLAttributes["class"] }>();
const forwardedProps = useForwardProps(reactiveOmit(props, "class"));
</script>

<template>
  <TabsTrigger
    v-bind="forwardedProps"
    :class="
      cn(
        'relative -mb-px inline-flex h-9 shrink-0 items-center justify-center gap-1.5 border-b-2 border-transparent px-1 text-[13px] font-medium whitespace-nowrap text-muted-foreground transition-colors duration-[110ms] outline-none hover:text-foreground focus-visible:bg-focus-background data-[state=active]:border-foreground data-[state=active]:text-foreground disabled:pointer-events-none disabled:opacity-50',
        props.class,
      )
    "
  >
    <slot />
  </TabsTrigger>
</template>
