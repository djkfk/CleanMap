<script setup lang="ts">
import { formatBytes } from "../core/treemap/layout";
import { useCartStore } from "../stores/cartStore";
import { useScanStore } from "../stores/scanStore";

const scanStore = useScanStore();
const cartStore = useCartStore();
</script>

<template>
  <footer class="relative bg-emerald-50/90 border-t border-emerald-200 px-4 py-2.5 shrink-0">
    <!-- 明细抽屉 -->
    <div
      v-if="cartStore.detailDrawerOpen && cartStore.items.length > 0"
      class="absolute bottom-full left-4 right-4 mb-2 rounded-xl bg-white border border-emerald-200 shadow-lg p-4 max-h-72 flex flex-col z-20"
    >
      <div class="flex items-center justify-between pb-2 border-b border-slate-100">
        <span class="text-sm font-semibold text-emerald-900">
          🟢 待清理清单明细（仅含纯绿安全缓存，100% 移入系统回收站）
        </span>
        <button
          type="button"
          @click="cartStore.detailDrawerOpen = false"
          class="text-xs text-slate-500 hover:text-slate-800 cursor-pointer"
        >
          收起 ✕
        </button>
      </div>
      <ul class="overflow-y-auto divide-y divide-slate-100 my-2">
        <li
          v-for="item in cartStore.items"
          :key="item.nodeId"
          class="py-2 flex items-center justify-between gap-3 text-xs"
        >
          <div class="min-w-0 flex-1">
            <div class="font-medium text-slate-800 truncate">{{ item.displayName }}</div>
            <div class="text-slate-400 truncate">{{ item.fullPath }}</div>
          </div>
          <span class="font-semibold text-emerald-700 shrink-0 tabular-nums">
            {{ formatBytes(item.diskSize) }}
          </span>
          <button
            type="button"
            @click="cartStore.removeFromCart(item.nodeId)"
            class="rounded border border-slate-200 px-2 py-0.5 text-slate-600 hover:bg-slate-100 cursor-pointer shrink-0"
          >
            移出
          </button>
        </li>
      </ul>
    </div>

    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="flex items-center gap-2.5 text-sm">
        <span
          class="inline-flex items-center gap-1 rounded-full bg-emerald-600 px-2.5 py-0.5 text-xs font-semibold text-white"
        >
          🟢 纯绿安全清单
        </span>
        <span v-if="cartStore.items.length > 0" class="text-emerald-950 font-medium">
          已选 <strong>{{ cartStore.items.length }}</strong> 项，预计可为您腾出
          <strong class="text-emerald-700 tabular-nums">{{ formatBytes(cartStore.totalBytes) }}</strong> 空间
        </span>
        <span v-else class="text-slate-600 text-xs">
          暂未勾选安全缓存项。点击画布上的 🟢 绿色块或顶部“一键全选安全缓存”即可加入。
        </span>
      </div>

      <div class="flex items-center gap-2">
        <button
          type="button"
          :disabled="cartStore.items.length === 0 || !scanStore.canTriggerCleanup"
          @click="cartStore.detailDrawerOpen = !cartStore.detailDrawerOpen"
          class="rounded-lg border border-emerald-300 bg-white px-3 py-1.5 text-sm font-medium text-emerald-800 hover:bg-emerald-50 disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
        >
          查看明细 ({{ cartStore.items.length }})
        </button>

        <button
          type="button"
          :disabled="cartStore.items.length === 0 || !scanStore.canTriggerCleanup || cartStore.busy"
          @click="cartStore.openPrecheck()"
          class="rounded-lg bg-emerald-600 px-4 py-1.5 text-sm font-semibold text-white shadow-2xs hover:bg-emerald-700 disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
        >
          🗑️ 一键安全清理（移入回收站）
        </button>
      </div>
    </div>
  </footer>
</template>
