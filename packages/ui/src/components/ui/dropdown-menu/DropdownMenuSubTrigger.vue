<script setup lang="ts">
import type { DropdownMenuSubTriggerProps } from "reka-ui";

import type { HTMLAttributes } from "vue";
import { PhCaretRight as ChevronRightIcon } from "@phosphor-icons/vue";
import { reactiveOmit } from "@vueuse/core";
import { cn } from "cn";
import { DropdownMenuSubTrigger, useForwardProps } from "reka-ui";

const props = defineProps<
  DropdownMenuSubTriggerProps & { class?: HTMLAttributes["class"]; inset?: boolean }
>();

const delegatedProps = reactiveOmit(props, "class", "inset");
const forwardedProps = useForwardProps(delegatedProps);
</script>

<template>
  <DropdownMenuSubTrigger
    data-slot="dropdown-menu-sub-trigger"
    :data-inset="inset ? '' : undefined"
    v-bind="forwardedProps"
    :class="
      cn(
        'focus:bg-hover-background focus:text-foreground data-open:bg-hover-background data-open:text-accent-foreground not-data-[variant=destructive]:focus:**:text-foreground gap-1.5 rounded-md px-2 py-1.5 text-sm data-inset:pl-7 [&_svg:not([class*=size-])]:size-4 flex cursor-default items-center outline-hidden select-none [&_svg]:pointer-events-none [&_svg]:shrink-0',
        props.class,
      )
    "
  >
    <slot />
    <ChevronRightIcon class="cn-rtl-flip ml-auto" />
  </DropdownMenuSubTrigger>
</template>
