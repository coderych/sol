<script setup lang="ts">
import type { TabsListProps } from "reka-ui";
import type { HTMLAttributes } from "vue";
import { reactiveOmit } from "@vueuse/core";
import { cn } from "cn";
import { TabsList } from "reka-ui";

const props = defineProps<TabsListProps & { class?: HTMLAttributes["class"] }>();
const delegatedProps = reactiveOmit(props, "class");
</script>

<template>
  <TabsList
    v-bind="delegatedProps"
    :class="
      cn(
        'flex h-10 w-full items-center justify-start gap-5 border-b border-border text-muted-foreground',
        props.class,
      )
    "
  >
    <slot />
  </TabsList>
</template>
