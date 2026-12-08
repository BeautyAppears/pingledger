<script setup lang="ts">
import { NConfigProvider, NMessageProvider, dateZhCN, zhCN } from 'naive-ui';
import App from './App.vue';
import { naiveTheme, themeOverrides } from './theme';
</script>

<template>
  <NConfigProvider
    :theme="naiveTheme"
    :theme-overrides="themeOverrides"
    :locale="zhCN"
    :date-locale="dateZhCN"
  >
    <NMessageProvider placement="top" :max="4">
      <App />
    </NMessageProvider>
  </NConfigProvider>
</template>
