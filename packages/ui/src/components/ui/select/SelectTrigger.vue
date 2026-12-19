<script setup lang="ts">
import type { SelectTriggerProps } from "reka-ui";

import type { HTMLAttributes } from "vue";
import { PhCaretDown as ChevronDownIcon } from "@phosphor-icons/vue";
import { reactiveOmit } from "@vueuse/core";
import { cn } from "cn";
import { SelectIcon, SelectTrigger, useForwardProps } from "reka-ui";

const props = withDefaults(
  defineProps<SelectTriggerProps & { class?: HTMLAttributes["class"]; size?: "sm" | "default" }>(),
  { size: "default" },
);

const delegatedProps = reactiveOmit(props, "class", "size");
const forwardedProps = useForwardProps(delegatedProps);
</script>

<template>
  <SelectTrigger
    data-slot="select-trigger"
    :data-size="size"
    v-bind="forwardedProps"
    :class="
      cn(
        'border-input data-placeholder:text-muted-foreground hover:bg-hover-background focus-visible:border-focus-border aria-invalid:border-destructive dark:aria-invalid:border-destructive/50 gap-1.5 rounded-lg border bg-card py-2 pr-2 pl-2.5 text-sm shadow-[var(--shadow-xs)] transition-[border-color,box-shadow,background-color] duration-[110ms] select-none data-[size=default]:h-8 data-[size=sm]:h-7 data-[size=sm]:gap-1 data-[size=sm]:rounded-[min(var(--radius-md),10px)] data-[size=sm]:pr-1.5 data-[size=sm]:pl-2 data-[size=sm]:text-xs *:data-[slot=select-value]:gap-1.5 [&_svg:not([class*=size-])]:size-4 flex w-fit items-center justify-between whitespace-nowrap outline-none disabled:cursor-not-allowed disabled:opacity-50 *:data-[slot=select-value]:line-clamp-1 *:data-[slot=select-value]:flex *:data-[slot=select-value]:items-center [&_svg]:pointer-events-none [&_svg]:shrink-0',
        props.class,
      )
    "
  >
    <slot />
    <SelectIcon as-child>
      <ChevronDownIcon class="text-muted-foreground size-4 pointer-events-none" />
    </SelectIcon>
  </SelectTrigger>
</template>
