<script setup lang="ts">
import { computed } from "vue";

const props = withDefaults(
  defineProps<{
    slug?: string | null;
    compact?: boolean;
  }>(),
  {
    slug: "wechat",
    compact: false,
  }
);

const isQQ = computed(() => props.slug === "qq");
const appTitle = computed(() => (isQQ.value ? "腾讯 QQ" : "电脑微信"));
const stepTexts = computed(() =>
  isQQ.value
    ? [
        "1. 打开电脑版 QQ，点击左下角【三横线菜单 → 设置】。",
        "2. 进入【文件管理】栏目，找到当前文件默认保存位置。",
        "3. 点击【更改】，选择 D 盘新建文件夹，QQ 将自动无损迁出全部记录。",
      ]
    : [
        "1. 打开电脑版微信，点击左下角【三横线菜单 → 设置】。",
        "2. 切换到【文件管理】页，查看当前微信文件存储路径。",
        "3. 点击【更改】并选定 D 盘空间充足的目录，微信会自动完整搬家。",
      ]
);
</script>

<template>
  <div class="rounded-xl border border-amber-200 bg-amber-50/70 p-3 space-y-2.5">
    <div class="flex items-center justify-between">
      <span class="text-xs font-semibold text-amber-900">
        📖 {{ appTitle }} · 3 步官方无损搬家教程
      </span>
      <span class="text-[11px] text-amber-700">零风险迁往 D 盘</span>
    </div>

    <!-- 纯内联矢量流程图（零位图开销） -->
    <svg
      viewBox="0 0 320 74"
      class="w-full h-auto rounded-lg bg-white border border-amber-100"
      aria-label="官方无损搬家三步示意图"
    >
      <defs>
        <marker id="arrow" markerWidth="6" markerHeight="6" refX="5" refY="3" orient="auto">
          <path d="M0,0 L6,3 L0,6 Z" fill="#d97706" />
        </marker>
      </defs>
      <rect x="8" y="10" width="84" height="54" rx="8" fill="#fef3c7" stroke="#f59e0b" />
      <text x="50" y="30" text-anchor="middle" font-size="11" font-weight="700" fill="#92400e">1. 打开设置</text>
      <text x="50" y="48" text-anchor="middle" font-size="10" fill="#78350f">左下角菜单</text>

      <path d="M96 37 L112 37" stroke="#d97706" stroke-width="2" marker-end="url(#arrow)" />

      <rect x="116" y="10" width="88" height="54" rx="8" fill="#fef3c7" stroke="#f59e0b" />
      <text x="160" y="30" text-anchor="middle" font-size="11" font-weight="700" fill="#92400e">2. 文件管理</text>
      <text x="160" y="48" text-anchor="middle" font-size="10" fill="#78350f">点击【更改】</text>

      <path d="M208 37 L224 37" stroke="#d97706" stroke-width="2" />

      <rect x="228" y="10" width="84" height="54" rx="8" fill="#ecfdf5" stroke="#10b981" />
      <text x="270" y="30" text-anchor="middle" font-size="11" font-weight="700" fill="#065f46">3. 选 D 盘</text>
      <text x="270" y="48" text-anchor="middle" font-size="10" fill="#047857">自动搬移完毕</text>
    </svg>

    <ol class="space-y-1 text-xs text-amber-950 leading-relaxed">
      <li v-for="step in stepTexts" :key="step">{{ step }}</li>
    </ol>
  </div>
</template>
