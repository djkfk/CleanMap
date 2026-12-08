<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import { formatBytes, type TreemapRect } from "../core/treemap/layout";
import { TreemapCanvasRenderer } from "../core/treemap/renderer";
import { useCartStore } from "../stores/cartStore";
import { useScanStore } from "../stores/scanStore";

const scanStore = useScanStore();
const cartStore = useCartStore();

const containerRef = ref<HTMLDivElement | null>(null);
const canvasRef = ref<HTMLCanvasElement | null>(null);
const renderer = ref<TreemapCanvasRenderer | null>(null);

const hoveredRect = ref<TreemapRect | null>(null);
const tooltipPos = ref({ left: 0, top: 0 });
let resizeObserver: ResizeObserver | null = null;

function syncRender(animate = true) {
  if (!renderer.value || !scanStore.viewport) return;
  renderer.value.setBlocks(
    scanStore.viewport.blocks,
    {
      selectedNodeId: scanStore.selectedNodeId,
      hoveredNodeId: hoveredRect.value?.block.nodeId ?? null,
      cartNodeIds: cartStore.itemIdsSet,
    },
    animate
  );
}

function syncOptionsOnly() {
  if (!renderer.value) return;
  renderer.value.updateOptions({
    selectedNodeId: scanStore.selectedNodeId,
    hoveredNodeId: hoveredRect.value?.block.nodeId ?? null,
    cartNodeIds: cartStore.itemIdsSet,
  });
}

onMounted(() => {
  if (!canvasRef.value || !containerRef.value) return;
  const r = new TreemapCanvasRenderer(canvasRef.value);
  renderer.value = r;
  const rect = containerRef.value.getBoundingClientRect();
  r.resize(rect.width, rect.height);

  resizeObserver = new ResizeObserver((entries) => {
    for (const entry of entries) {
      r.resize(entry.contentRect.width, entry.contentRect.height);
      syncRender(false);
    }
  });
  resizeObserver.observe(containerRef.value);
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  renderer.value?.destroy();
});

watch(
  () => scanStore.viewport,
  () => syncRender(true)
);

watch(
  () => [scanStore.selectedNodeId, cartStore.items.length],
  () => syncOptionsOnly()
);

function handleMouseMove(ev: MouseEvent) {
  if (!renderer.value || !canvasRef.value || !containerRef.value) return;
  const bounds = canvasRef.value.getBoundingClientRect();
  const x = ev.clientX - bounds.left;
  const y = ev.clientY - bounds.top;
  const hit = renderer.value.hitTest(x, y);
  hoveredRect.value = hit;
  syncOptionsOnly();

  if (hit) {
    const tipW = 240;
    const tipH = 92;
    let left = x + 14;
    let top = y + 14;
    if (left + tipW > bounds.width) left = Math.max(6, x - tipW - 10);
    if (top + tipH > bounds.height) top = Math.max(6, y - tipH - 10);
    tooltipPos.value = { left, top };
  }
}

function handleMouseLeave() {
  hoveredRect.value = null;
  syncOptionsOnly();
}

function handleClick(ev: MouseEvent) {
  if (!renderer.value || !canvasRef.value) return;
  const bounds = canvasRef.value.getBoundingClientRect();
  const hit = renderer.value.hitTest(ev.clientX - bounds.left, ev.clientY - bounds.top);
  if (hit && hit.block.nodeId >= 0) {
    void scanStore.selectNode(hit.block.nodeId);
  }
}

function handleDblClick(ev: MouseEvent) {
  if (!renderer.value || !canvasRef.value) return;
  const bounds = canvasRef.value.getBoundingClientRect();
  const hit = renderer.value.hitTest(ev.clientX - bounds.left, ev.clientY - bounds.top);
  if (hit && hit.block.nodeId >= 0) {
    void scanStore.drillDown(hit.block.nodeId);
  }
}

function riskIcon(kind: string): string {
  switch (kind) {
    case "green":
      return "🟢";
    case "yellow":
      return "🟡";
    case "red":
      return "🔴";
    case "recycleBin":
      return "♻️";
    default:
      return "⚪";
  }
}
</script>

<template>
  <section class="flex flex-col h-full bg-slate-50 min-w-0">
    <!-- 树图顶部导航与图例 -->
    <div
      class="flex flex-wrap items-center justify-between gap-2 px-4 py-2 bg-white border-b border-slate-200 shrink-0"
    >
      <div class="flex flex-wrap items-center gap-1.5 text-xs min-w-0">
        <button
          type="button"
          :disabled="scanStore.appState !== 'browsing'"
          @click="scanStore.goRoot()"
          class="rounded-md border border-slate-300 bg-white px-2.5 py-1 font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
        >
          🏠 根目录
        </button>
        <button
          type="button"
          :disabled="!scanStore.canGoBack"
          @click="scanStore.goBack()"
          class="rounded-md border border-slate-300 bg-white px-2.5 py-1 font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
        >
          ⬅ 返回上一级
        </button>

        <nav v-if="scanStore.viewport" class="flex flex-wrap items-center gap-1 ml-1 text-slate-600">
          <template
            v-for="(crumb, idx) in scanStore.viewport.breadcrumbs"
            :key="crumb.nodeId"
          >
            <span v-if="idx > 0" class="text-slate-400">›</span>
            <button
              type="button"
              :disabled="scanStore.appState !== 'browsing'"
              @click="scanStore.jumpBreadcrumb(crumb.nodeId)"
              :class="[
                'rounded px-1.5 py-0.5 hover:bg-slate-100 cursor-pointer truncate max-w-44',
                idx === scanStore.viewport.breadcrumbs.length - 1
                  ? 'font-semibold text-slate-900'
                  : 'text-slate-600',
              ]"
            >
              {{ crumb.label }}
            </button>
          </template>
        </nav>
      </div>

      <div class="flex flex-wrap items-center gap-2.5 text-[11px] text-slate-600">
        <span>🟢 安全可清</span>
        <span>🟡 谨慎/搬家</span>
        <span>🔴 系统禁区</span>
        <span>♻️ 回收站</span>
        <span>⚪ 未知</span>
        <span v-if="scanStore.viewport" class="text-slate-400">
          | 共 {{ scanStore.viewport.blocks.length }} 块
        </span>
      </div>
    </div>

    <!-- Canvas 宿主区域 -->
    <div ref="containerRef" class="relative flex-1 min-h-64 overflow-hidden">
      <canvas
        ref="canvasRef"
        @mousemove="handleMouseMove"
        @mouseleave="handleMouseLeave"
        @click="handleClick"
        @dblclick="handleDblClick"
        class="block w-full h-full cursor-pointer"
      />

      <!-- 未扫描初始空态 -->
      <div
        v-if="!scanStore.viewport"
        class="absolute inset-0 flex flex-col items-center justify-center p-6 text-center bg-slate-50"
      >
        <div class="max-w-md space-y-3 bg-white p-7 rounded-2xl border border-slate-200 shadow-xs">
          <div class="text-4xl">🧹</div>
          <h2 class="text-lg font-bold text-slate-900">看得懂、分得清、删得安心</h2>
          <p class="text-xs text-slate-600 leading-relaxed">
            点击上方 <strong>「🔍 一键扫描 C 盘」</strong>，系统将在数秒内绘制按真实占用面积排列的中文矩形树图，
            自动标注绿色可清缓存与红色系统禁区，绝不误删。
          </p>
          <button
            type="button"
            :disabled="!scanStore.canTriggerScan"
            @click="scanStore.startScan()"
            class="rounded-xl bg-emerald-600 px-5 py-2.5 text-sm font-semibold text-white hover:bg-emerald-700 cursor-pointer disabled:opacity-50"
          >
            🔍 立即扫描 {{ scanStore.selectedTargetPath }}
          </button>
        </div>
      </div>

      <!-- 当前子目录已全部清理干净空态 -->
      <div
        v-else-if="scanStore.viewport.blocks.length === 0"
        class="absolute inset-0 flex flex-col items-center justify-center p-6 text-center bg-slate-50/90"
      >
        <div class="space-y-3 bg-white p-6 rounded-xl border border-slate-200">
          <div class="text-3xl">✨</div>
          <div class="text-sm font-semibold text-slate-800">当前目录已清理干净</div>
          <div class="flex justify-center gap-2">
            <button
              v-if="scanStore.canGoBack"
              type="button"
              @click="scanStore.goBack()"
              class="rounded-lg border border-slate-300 px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 cursor-pointer"
            >
              ⬅ 返回上一级
            </button>
            <button
              type="button"
              @click="scanStore.goRoot()"
              class="rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-700 cursor-pointer"
            >
              🏠 回到根目录
            </button>
          </div>
        </div>
      </div>

      <!-- 悬停浮层 Tooltip -->
      <div
        v-if="hoveredRect"
        :style="{ left: `${tooltipPos.left}px`, top: `${tooltipPos.top}px` }"
        class="pointer-events-none absolute z-30 w-60 rounded-lg bg-slate-900/95 text-white p-2.5 shadow-lg text-xs space-y-1"
      >
        <div class="font-semibold flex items-center gap-1.5">
          <span>{{ riskIcon(hoveredRect.block.riskLevel.kind) }}</span>
          <span class="truncate">{{ hoveredRect.block.displayName }}</span>
        </div>
        <div class="text-[11px] text-slate-300 truncate">{{ hoveredRect.block.name }}</div>
        <div class="font-bold text-emerald-300 tabular-nums">
          {{ formatBytes(hoveredRect.block.diskSize) }}
        </div>
        <div v-if="hoveredRect.block.canDrillDown" class="text-[11px] text-amber-300 pt-0.5">
          双击放大查看内部子目录
        </div>
      </div>
    </div>
  </section>
</template>
