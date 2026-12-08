<script setup lang="ts">
import { onMounted, ref } from "vue";
import { tauriApi } from "./api/tauri";

const readyText = ref("明白清 ClearMap 脚手架就绪");

onMounted(async () => {
  try {
    const ctx = await tauriApi.getAppContext();
    readyText.value = `明白清 ClearMap 脚手架就绪（管理员模式: ${ctx.isElevated ? "是" : "否"}）`;
  } catch {
    // 非 Tauri 环境预览时保留默认文案
  }
});
</script>

<template>
  <main class="min-h-screen flex items-center justify-center bg-slate-50 text-slate-800">
    <div class="p-6 rounded-xl bg-white shadow-sm border border-slate-200">
      <h1 class="text-xl font-semibold text-emerald-700">{{ readyText }}</h1>
    </div>
  </main>
</template>
