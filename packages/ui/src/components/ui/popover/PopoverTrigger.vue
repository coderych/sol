<script setup lang="ts">
import type { PopoverTriggerProps } from "reka-ui";
import { reactiveOmit } from "@vueuse/core";
import { PopoverTrigger, useForwardProps } from "reka-ui";

const props = defineProps<PopoverTriggerProps>();
const forwarded = useForwardProps(reactiveOmit(props, "asChild", "as"));
</script>

<template>
  <PopoverTrigger v-bind="forwarded" :as-child="props.asChild" :as="props.as">
    <slot />
  </PopoverTrigger>
</template>
