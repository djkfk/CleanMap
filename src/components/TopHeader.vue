<script setup lang="ts">
import { computed, ref } from "vue";
import { tauriApi } from "../api/tauri";
import { formatBytes } from "../core/treemap/layout";
import { useCartStore } from "../stores/cartStore";
import { useScanStore } from "../stores/scanStore";

const scanStore = useScanStore();
const cartStore = useCartStore();

const customMode = ref(false);
const customInputPath = ref("");

const scanButtonLabel = computed(() => {
  if (scanStore.appState === "scanning") return "正在扫描...";
  const target = scanStore.selectedTargetPath.trim();
  if (/^[A-Za-z]:\\?$/.test(target)) {
    const letter = target[0].toUpperCase();
    return `一键扫描 ${letter} 盘`;
  }
  return "扫描指定文件夹";
});

const selectAllGreenLabel = computed(() => {
  if (scanStore.allGreenCount === 0 && scanStore.viewport) {
    return "暂无剩余安全缓存";
  }
  if (
    scanStore.allGreenCount > 0 &&
    cartStore.items.length >= scanStore.allGreenCount
  ) {
    return "取消全选安全缓存";
  }
  return scanStore.allGreenCount > 0
    ? `一键全选安全缓存 (${scanStore.allGreenCount}项)`
    : "一键全选安全缓存";
});

const driveSegments = computed(() => {
  const d = scanStore.activeDrive;
  if (!d || d.totalBytes <= 0) {
    return {
      normalUsed: 0,
      recycle: 0,
      free: 0,
      normalPct: 0,
      recyclePct: 0,
      freePct: 100,
      label: "C:\\",
      total: 0,
    };
  }
  const normalUsed = Math.max(0, d.usedBytes - d.recycleBinBytes);
  const normalPct = (normalUsed / d.totalBytes) * 100;
  const recyclePct = (d.recycleBinBytes / d.totalBytes) * 100;
  const freePct = Math.max(0, 100 - normalPct - recyclePct);
  return {
    normalUsed,
    recycle: d.recycleBinBytes,
    free: d.freeBytes,
    normalPct,
    recyclePct,
    freePct,
    label: d.label,
    total: d.totalBytes,
  };
});

function onSelectChange(ev: Event) {
  const val = (ev.target as HTMLSelectElement).value;
  if (val === "__custom__") {
    customMode.value = true;
    customInputPath.value = scanStore.selectedTargetPath;
  } else {
    customMode.value = false;
    scanStore.selectedTargetPath = val;
  }
}

function submitCustomScan() {
  if (!customInputPath.value.trim()) return;
  customMode.value = false;
  void scanStore.startScan(customInputPath.value.trim());
}

async function openRecycleBin() {
  try {
    await tauriApi.openSystemTool("recycle_bin");
  } catch (err) {
    scanStore.showToast(`无法打开回收站: ${String(err)}`);
  }
}
</script>

<template>
  <header class="bg-white border-b border-slate-200 px-4 py-2.5 shadow-2xs shrink-0">
    <!-- 第一行：品牌、权限徽章、扫描控制与全局动作 -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="flex items-center gap-3">
        <div class="flex items-center gap-2">
          <span
            class="inline-flex h-7 w-7 items-center justify-center rounded-lg bg-emerald-600 text-white font-bold text-sm"
          >
            清
          </span>
          <span class="text-base font-bold text-slate-900 tracking-tight">明白清 ClearMap</span>
        </div>

        <span
          v-if="scanStore.isElevated"
          class="inline-flex items-center gap-1 rounded-full bg-emerald-50 border border-emerald-200 px-2.5 py-0.5 text-xs font-medium text-emerald-700"
        >
          ● 管理员完整模式
        </span>
        <span
          v-else
          class="inline-flex items-center gap-1 rounded-full bg-amber-50 border border-amber-200 px-2.5 py-0.5 text-xs font-medium text-amber-800"
        >
          ● 普通权限降级模式
        </span>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <select
          :disabled="!scanStore.canTriggerScan"
          :value="customMode ? '__custom__' : scanStore.selectedTargetPath"
          @change="onSelectChange"
          class="rounded-lg border border-slate-300 bg-white px-2.5 py-1.5 text-sm text-slate-700 focus:border-emerald-500 focus:outline-none disabled:opacity-50"
        >
          <option
            v-for="drv in scanStore.drives"
            :key="drv.rootPath"
            :value="drv.rootPath"
          >
            {{ drv.label }}
          </option>
          <option v-if="scanStore.drives.length === 0" value="C:\">C:\ 系统盘</option>
          <option value="__custom__">指定文件夹...</option>
        </select>

        <div v-if="customMode" class="flex items-center gap-1.5">
          <input
            v-model="customInputPath"
            type="text"
            placeholder="例如 D:\Downloads"
            class="w-48 rounded-lg border border-slate-300 px-2.5 py-1.5 text-sm focus:border-emerald-500 focus:outline-none"
            @keyup.enter="submitCustomScan"
          />
          <button
            type="button"
            @click="submitCustomScan"
            :disabled="!scanStore.canTriggerScan"
            class="rounded-lg bg-emerald-600 px-3 py-1.5 text-sm font-medium text-white hover:bg-emerald-700 disabled:opacity-50"
          >
            开始扫描
          </button>
        </div>

        <button
          v-else
          type="button"
          :disabled="!scanStore.canTriggerScan"
          @click="scanStore.startScan()"
          class="rounded-lg bg-emerald-600 px-4 py-1.5 text-sm font-semibold text-white shadow-2xs hover:bg-emerald-700 transition disabled:opacity-50 cursor-pointer disabled:cursor-not-allowed"
        >
          🔍 {{ scanButtonLabel }}
        </button>

        <button
          type="button"
          :disabled="!scanStore.canTriggerCleanup"
          @click="cartStore.toggleAllGreen()"
          class="rounded-lg border border-emerald-300 bg-emerald-50 px-3 py-1.5 text-sm font-medium text-emerald-800 hover:bg-emerald-100 transition disabled:opacity-45 cursor-pointer disabled:cursor-not-allowed"
        >
          ✨ {{ selectAllGreenLabel }}
        </button>

        <button
          type="button"
          :disabled="scanStore.appState === 'scanning' || scanStore.appState === 'cleaning'"
          @click="cartStore.loadHistory()"
          class="rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium text-slate-700 hover:bg-slate-50 transition disabled:opacity-50 cursor-pointer"
        >
          📜 历史记录
        </button>

        <button
          data-testid="btn-open-ai-settings"
          type="button"
          @click="scanStore.openAiSettings()"
          class="inline-flex items-center gap-1.5 rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium text-slate-700 hover:bg-slate-50 transition cursor-pointer"
          title="配置 AI 大模型分析未知文件夹"
        >
          <span
            :class="[
              'inline-block h-2 w-2 rounded-full',
              scanStore.aiConfig.enabled && scanStore.aiConfig.isConfigured
                ? 'bg-emerald-500'
                : 'bg-slate-300',
            ]"
          />
          🤖 AI 设置
        </button>
      </div>
    </div>

    <!-- 第二行：三段式磁盘容量条 -->
    <div v-if="driveSegments.total > 0" class="mt-2.5 flex flex-wrap items-center gap-3 text-xs">
      <div class="font-medium text-slate-700 shrink-0">{{ driveSegments.label }}</div>
      <div class="flex-1 min-w-52 h-3 rounded-full bg-slate-200 overflow-hidden flex">
        <div
          class="bg-slate-600 transition-all duration-300"
          :style="{ width: `${driveSegments.normalPct}%` }"
          :title="`常规已用: ${formatBytes(driveSegments.normalUsed)}`"
        />
        <div
          class="bg-blue-500 transition-all duration-300"
          :style="{ width: `${driveSegments.recyclePct}%` }"
          :title="`回收站暂存: ${formatBytes(driveSegments.recycle)}`"
        />
        <div
          class="bg-emerald-200 transition-all duration-300"
          :style="{ width: `${driveSegments.freePct}%` }"
          :title="`剩余可用: ${formatBytes(driveSegments.free)}`"
        />
      </div>
      <div class="flex flex-wrap items-center gap-3 text-slate-600">
        <span class="inline-flex items-center gap-1">
          <i class="w-2.5 h-2.5 rounded-xs bg-slate-600 inline-block" />
          常规已用 {{ formatBytes(driveSegments.normalUsed) }}
        </span>
        <span class="inline-flex items-center gap-1 text-blue-700 font-medium">
          <i class="w-2.5 h-2.5 rounded-xs bg-blue-500 inline-block" />
          ♻️ 回收站暂存 {{ formatBytes(driveSegments.recycle) }}
        </span>
        <span class="inline-flex items-center gap-1 text-emerald-700 font-medium">
          <i class="w-2.5 h-2.5 rounded-xs bg-emerald-300 inline-block" />
          剩余 {{ formatBytes(driveSegments.free) }}
        </span>
        <button
          type="button"
          @click="openRecycleBin"
          class="text-blue-600 hover:text-blue-800 underline cursor-pointer font-medium"
        >
          打开回收站以真正释放空间
        </button>
      </div>
    </div>

    <!-- 条件展开条 1：UAC 降级温和提示 -->
    <div
      v-if="!scanStore.isElevated"
      class="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-lg bg-amber-50 border border-amber-200 px-3 py-1.5 text-xs text-amber-900"
    >
      <span>
        当前为普通权限降级模式，受系统保护的目录已合并展示为“未授权访问的系统目录”，不影响常规缓存与个人目录安全清理。
      </span>
      <button
        type="button"
        @click="scanStore.requestElevation()"
        class="rounded-md bg-amber-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-amber-700 cursor-pointer shrink-0"
      >
        一键重新提权完整扫描
      </button>
    </div>

    <!-- 条件展开条 2：实时扫描进度条 -->
    <div
      v-if="scanStore.appState === 'scanning'"
      class="mt-2 flex items-center gap-3 rounded-lg bg-emerald-50 border border-emerald-200 px-3 py-2 text-xs text-emerald-900"
    >
      <div class="flex-1 min-w-0">
        <div class="flex items-center justify-between mb-1">
          <span class="truncate font-medium">
            正在扫描：{{ scanStore.scanProgress?.currentHintPath || scanStore.selectedTargetPath }}
          </span>
          <span class="shrink-0 ml-2 tabular-nums">
            已扫 {{ (scanStore.scanProgress?.scannedFiles ?? 0).toLocaleString() }} 个文件 ·
            {{ ((scanStore.scanProgress?.elapsedMs ?? 0) / 1000).toFixed(1) }}s ·
            {{ (scanStore.scanProgress?.percent ?? 0).toFixed(0) }}%
          </span>
        </div>
        <div class="h-2 w-full rounded-full bg-emerald-100 overflow-hidden">
          <div
            class="h-full bg-emerald-600 transition-all duration-150"
            :style="{ width: `${Math.min(100, scanStore.scanProgress?.percent ?? 5)}%` }"
          />
        </div>
      </div>
      <button
        type="button"
        @click="scanStore.cancelScan()"
        class="rounded-md border border-rose-300 bg-white px-3 py-1 text-xs font-medium text-rose-700 hover:bg-rose-50 cursor-pointer shrink-0"
      >
        中止
      </button>
    </div>
  </header>
</template>
