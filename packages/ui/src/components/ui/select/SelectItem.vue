<script setup lang="ts">
import type { SelectItemProps } from "reka-ui";

import type { HTMLAttributes } from "vue";
import { PhCheck as CheckIcon } from "@phosphor-icons/vue";
import { reactiveOmit } from "@vueuse/core";
import { cn } from "cn";
import { SelectItem, SelectItemIndicator, SelectItemText, useForwardProps } from "reka-ui";

const props = defineProps<SelectItemProps & { class?: HTMLAttributes["class"] }>();

const delegatedProps = reactiveOmit(props, "class");

const forwardedProps = useForwardProps(delegatedProps);
</script>

<template>
  <SelectItem
    data-slot="select-item"
    v-bind="forwardedProps"
    :class="
      cn(
        'focus:bg-hover-background focus:text-foreground not-data-[variant=destructive]:focus:**:text-foreground gap-1.5 rounded-md py-1.5 pr-8 pl-2 text-sm [&_svg:not([class*=size-])]:size-4 *:[span]:last:flex *:[span]:last:items-center *:[span]:last:gap-2 relative flex w-full cursor-default items-center outline-hidden select-none data-[disabled]:pointer-events-none data-[disabled]:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 group-data-[size=sm]/select-content:min-h-6 group-data-[size=sm]/select-content:rounded-sm group-data-[size=sm]/select-content:py-1 group-data-[size=sm]/select-content:pr-7 group-data-[size=sm]/select-content:pl-1.5 group-data-[size=sm]/select-content:text-xs',
        props.class,
      )
    "
  >
    <span class="pointer-events-none absolute right-2 flex size-4 items-center justify-center">
      <SelectItemIndicator>
        <slot name="indicator-icon">
          <CheckIcon class="pointer-events-none" />
        </slot>
      </SelectItemIndicator>
    </span>

    <SelectItemText>
      <slot />
    </SelectItemText>
  </SelectItem>
</template>
