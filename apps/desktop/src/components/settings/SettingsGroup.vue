<script setup lang="ts">
withDefaults(
  defineProps<{
    title: string;
    description?: string;
    level?: 2 | 3;
  }>(),
  { level: 2 },
);
</script>

<template>
  <section class="sol-settings-group">
    <header class="sol-settings-group-header">
      <div class="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-3 gap-y-0.5">
        <component :is="level === 3 ? 'h3' : 'h2'" class="sol-settings-group-title shrink-0">
          {{ title }}
        </component>
        <p v-if="description" class="sol-settings-group-description min-w-0">{{ description }}</p>
      </div>
      <slot name="actions" />
    </header>
    <div class="sol-settings-group-card">
      <div class="sol-settings-group-body">
        <slot />
      </div>
    </div>
  </section>
</template>
