<script setup lang="ts">
import { computed, ref } from "vue";
import { tauriApi } from "../api/tauri";
import { formatBytes } from "../core/treemap/layout";
import { useCartStore } from "../stores/cartStore";
import { useScanStore } from "../stores/scanStore";
import MigrationGuideModal from "./MigrationGuideModal.vue";

const scanStore = useScanStore();
const cartStore = useCartStore();
const aiPreviewOpen = ref(false);

const detail = computed(() => scanStore.selectedNodeDetail);
const risk = computed(() => detail.value?.semantic.riskLevel);

const badgeInfo = computed(() => {
  const r = risk.value;
  if (!r) return { label: "未选择", cls: "bg-slate-100 text-slate-700" };
  switch (r.kind) {
    case "green":
      return {
        label: "🟢 可放心安全清理",
        cls: "bg-emerald-100 text-emerald-800 border border-emerald-200",
      };
    case "yellow":
      return {
        label: "🟡 个人数据 / 谨慎处理",
        cls: "bg-amber-100 text-amber-900 border border-amber-200",
      };
    case "red":
      return {
        label: "🔴 系统核心保护禁区",
        cls: "bg-rose-100 text-rose-800 border border-rose-200",
      };
    case "recycleBin":
      return {
        label: "♻️ 系统回收站暂存区",
        cls: "bg-blue-100 text-blue-800 border border-blue-200",
      };
    case "unknown":
      return {
        label: "⚪ 未知 / 受限目录",
        cls: "bg-slate-100 text-slate-700 border border-slate-200",
      };
  }
});

const sourceLabel = computed(() => {
  switch (detail.value?.semantic.source) {
    case "l1Builtin":
      return "L1 内置高置信度规则";
    case "l1Fingerprint":
      return "L1 软件结构指纹识别";
    case "l2Registry":
      return "L2 本机安装记录关联";
    case "l2PeSignature":
      return "L2 程序数字/版本签名";
    case "systemVirtual":
      return "系统卷空间对齐虚拟块";
    default:
      return "未命中已知软件特征";
  }
});

const lastModifiedText = computed(() => {
  const mt = detail.value?.latestMtime ?? 0;
  if (!mt) return "未知";
  const diffDays = Math.max(0, Math.floor((Date.now() / 1000 - mt) / 86400));
  if (diffDays === 0) return "今天";
  if (diffDays === 1) return "昨天";
  return `${diffDays} 天前`;
});

const inCart = computed(() =>
  detail.value ? cartStore.isInCart(detail.value.nodeId) : false
);

const maskedPreviewPath = computed(() => {
  const p = detail.value?.fullPath ?? "";
  return p.replace(/C:\\Users\\[^\\]+/i, "%USERPROFILE%").replace(/\\/g, "/");
});

function handleToggleCart() {
  if (!detail.value) return;
  cartStore.toggleGreenItem(
    {
      nodeId: detail.value.nodeId,
      displayName: detail.value.semantic.displayName || detail.value.name,
      fullPath: detail.value.fullPath,
      diskSize: detail.value.diskSize,
    },
    detail.value.semantic.riskLevel
  );
}

async function openInExplorer() {
  if (!detail.value) return;
  try {
    await tauriApi.openInExplorer(detail.value.nodeId);
    scanStore.showToast("已在资源管理器中为您高亮定位该文件夹");
  } catch (err) {
    scanStore.showToast(`定位失败: ${String(err)}`);
  }
}

async function openSystemTool(kind: "recycle_bin" | "disk_cleanup") {
  try {
    await tauriApi.openSystemTool(kind);
  } catch (err) {
    scanStore.showToast(`无法打开系统工具: ${String(err)}`);
  }
}
</script>

<template>
  <aside
    class="bg-white border-t lg:border-t-0 lg:border-l border-slate-200 p-4 flex flex-col overflow-y-auto h-full"
  >
    <div class="flex items-center justify-between pb-2.5 border-b border-slate-100 shrink-0">
      <h2 class="text-sm font-bold text-slate-900">📋 文件夹人话说明书</h2>
      <span v-if="scanStore.detailLoading" class="text-xs text-slate-400">补探签名中...</span>
    </div>

    <div
      v-if="!detail"
      class="flex-1 flex flex-col items-center justify-center text-center text-slate-500 p-6 space-y-2"
    >
      <div class="text-3xl">🗺️</div>
      <div class="text-sm font-medium text-slate-700">点击左侧任意色块查看详情</div>
      <p class="text-xs text-slate-400 max-w-xs">
        明白清会把晦涩的英文文件夹翻译为通俗中文说明，帮您看清是谁生成的、删了会有什么影响。
      </p>
    </div>

    <div v-else class="flex-1 flex flex-col space-y-3.5 pt-3">
      <!-- 风险徽章与来源 -->
      <div class="flex flex-wrap items-center justify-between gap-2">
        <span :class="['rounded-full px-2.5 py-0.5 text-xs font-semibold', badgeInfo.cls]">
          {{ badgeInfo.label }}
        </span>
        <span class="text-[11px] rounded bg-slate-100 px-2 py-0.5 text-slate-600">
          {{ sourceLabel }}
        </span>
      </div>

      <!-- 名称与完整路径 -->
      <div>
        <h3 class="text-base font-bold text-slate-900 leading-snug">
          {{ detail.semantic.displayName || detail.name }}
        </h3>
        <div v-if="detail.semantic.vendor" class="text-xs text-slate-600 mt-0.5">
          归属软件 / 厂商：<span class="font-medium text-slate-800">{{ detail.semantic.vendor }}</span>
        </div>
        <div
          class="mt-1.5 rounded-md bg-slate-50 border border-slate-200 px-2.5 py-1.5 text-[11px] font-mono text-slate-600 break-all select-text"
        >
          {{ detail.fullPath }}
        </div>
      </div>

      <!-- 容量卡片 -->
      <div class="grid grid-cols-3 gap-2 rounded-xl bg-slate-50 border border-slate-200 p-2.5 text-center">
        <div>
          <div class="text-[11px] text-slate-500">占用空间</div>
          <div class="text-sm font-bold text-slate-900 tabular-nums">
            {{ formatBytes(detail.diskSize) }}
          </div>
        </div>
        <div>
          <div class="text-[11px] text-slate-500">占已用比例</div>
          <div class="text-sm font-bold text-slate-900 tabular-nums">{{ detail.usedPercent }}%</div>
        </div>
        <div>
          <div class="text-[11px] text-slate-500">最近活跃</div>
          <div class="text-sm font-semibold text-slate-800">{{ lastModifiedText }}</div>
        </div>
      </div>

      <!-- L2 疑似残留温和提醒 -->
      <div
        v-if="detail.semantic.isSuspectedResidual"
        class="rounded-lg bg-amber-50 border border-amber-200 px-3 py-2 text-xs text-amber-900"
      >
        🔎 <strong>疑似已卸载软件残留：</strong>本机已安装软件清单中未查到此程序，建议点击下方按钮打开文件夹确认后清理。
      </div>

      <!-- 两段式白话说明书 -->
      <div class="space-y-2.5 text-xs leading-relaxed">
        <div class="rounded-lg bg-slate-50 p-2.5 border border-slate-100">
          <div class="font-semibold text-slate-800 mb-1">💡 它是干什么的？</div>
          <p class="text-slate-700">{{ detail.semantic.whatIsIt }}</p>
        </div>
        <div class="rounded-lg bg-slate-50 p-2.5 border border-slate-100">
          <div class="font-semibold text-slate-800 mb-1">🛡️ 删了会怎样？</div>
          <p class="text-slate-700">{{ detail.semantic.impactOfDelete }}</p>
        </div>
      </div>

      <!-- 文件构成 Top 3 -->
      <div v-if="detail.topExts.length > 0" class="space-y-1.5">
        <div class="text-xs font-semibold text-slate-700">内部主要文件类型构成</div>
        <div class="space-y-1">
          <div
            v-for="item in detail.topExts"
            :key="item.ext"
            class="flex items-center gap-2 text-xs"
          >
            <span class="w-16 font-mono text-slate-600 truncate">
              .{{ item.ext || "无后缀" }}
            </span>
            <div class="flex-1 h-2 rounded-full bg-slate-100 overflow-hidden">
              <div
                class="h-full bg-slate-500 rounded-full"
                :style="{ width: `${Math.min(100, item.permille / 10)}%` }"
              />
            </div>
            <span class="w-12 text-right tabular-nums text-slate-600">
              {{ (item.permille / 10).toFixed(1) }}%
            </span>
          </div>
        </div>
      </div>

      <!-- 专属扩展区：官方搬家向导 -->
      <MigrationGuideModal
        v-if="risk?.kind === 'yellow' && risk.action === 'guideOnly'"
        :slug="detail.semantic.migrationGuideSlug"
        compact
      />

      <!-- 专属扩展区：V1.5 脱敏 AI 目录顾问预览 -->
      <div
        v-if="risk?.kind === 'unknown' && aiPreviewOpen"
        class="rounded-lg border border-slate-200 bg-slate-50 p-2.5 text-[11px] text-slate-700 space-y-1"
      >
        <div class="font-semibold text-slate-800">V1.5 脱敏特征预览（本地零联网）</div>
        <div>脱敏路径：<code class="text-slate-900">{{ maskedPreviewPath }}</code></div>
        <div>仅向 AI 发送脱敏结构与扩展名分布，绝不读取任何文件内容。</div>
      </div>

      <!-- 七态权限隔离操作按钮区 -->
      <div class="pt-2 border-t border-slate-100 space-y-2 mt-auto">
        <!-- 1. Green -->
        <button
          v-if="risk?.kind === 'green'"
          data-testid="btn-add-cart"
          type="button"
          :disabled="!scanStore.canTriggerCleanup"
          @click="handleToggleCart"
          :class="[
            'w-full rounded-lg px-3 py-2 text-sm font-semibold transition cursor-pointer disabled:opacity-50',
            inCart
              ? 'bg-emerald-100 text-emerald-900 border border-emerald-300 hover:bg-emerald-200'
              : 'bg-emerald-600 text-white hover:bg-emerald-700',
          ]"
        >
          {{
            inCart
              ? "✓ 已在待清理清单中（点击移出）"
              : `➕ 加入待清理清单 (${formatBytes(detail.diskSize)})`
          }}
        </button>

        <!-- 2. Yellow::SystemCleanTool -->
        <button
          v-else-if="risk?.kind === 'yellow' && risk.action === 'systemCleanTool'"
          data-testid="btn-system-clean"
          type="button"
          @click="openSystemTool('disk_cleanup')"
          class="w-full rounded-lg bg-amber-600 px-3 py-2 text-sm font-semibold text-white hover:bg-amber-700 cursor-pointer"
        >
          🛠️ 打开系统磁盘清理工具安全释放
        </button>

        <!-- 3. Yellow::ConfirmRecycle -->
        <button
          v-else-if="risk?.kind === 'yellow' && risk.action === 'confirmRecycle'"
          data-testid="btn-yellow-recycle"
          type="button"
          :disabled="!scanStore.canTriggerCleanup"
          @click="cartStore.requestYellowConfirm(detail)"
          class="w-full rounded-lg border border-amber-400 bg-amber-50 px-3 py-2 text-sm font-semibold text-amber-900 hover:bg-amber-100 cursor-pointer disabled:opacity-50"
        >
          ⚠️ 移入回收站（需二次确认）
        </button>

        <!-- 4. Red -->
        <div
          v-else-if="risk?.kind === 'red'"
          class="w-full rounded-lg bg-rose-50 border border-rose-200 px-3 py-2 text-xs font-semibold text-rose-800 text-center"
        >
          🔒 系统保护中 · 界面与底层已物理禁止删除
        </div>

        <!-- 5. RecycleBin -->
        <button
          v-else-if="risk?.kind === 'recycleBin'"
          data-testid="btn-open-recycle-bin"
          type="button"
          @click="openSystemTool('recycle_bin')"
          class="w-full rounded-lg bg-blue-600 px-3 py-2 text-sm font-semibold text-white hover:bg-blue-700 cursor-pointer"
        >
          ♻️ 打开系统回收站查看
        </button>

        <!-- 6. Unknown -->
        <button
          v-else-if="risk?.kind === 'unknown'"
          data-testid="btn-ai-preview"
          type="button"
          @click="aiPreviewOpen = !aiPreviewOpen"
          class="w-full rounded-lg border border-slate-300 bg-slate-50 px-3 py-2 text-xs font-medium text-slate-700 hover:bg-slate-100 cursor-pointer"
        >
          ✨ 预览 V1.5 脱敏 AI 目录顾问（V1.0 纯离线）
        </button>

        <!-- 次级辅助按钮组 -->
        <div class="flex flex-wrap gap-2">
          <button
            v-if="detail.kind !== 'virtualUnaccounted'"
            type="button"
            @click="openInExplorer"
            class="flex-1 rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 cursor-pointer"
          >
            📂 打开文件夹自己看看
          </button>
          <button
            v-else-if="!scanStore.isElevated"
            type="button"
            @click="scanStore.requestElevation()"
            class="flex-1 rounded-lg bg-amber-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-amber-700 cursor-pointer"
          >
            🔑 提权查看受限目录明细
          </button>

          <button
            v-if="detail.canDrillDown"
            type="button"
            :disabled="!scanStore.canTriggerCleanup"
            @click="scanStore.drillDown(detail.nodeId)"
            class="flex-1 rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 cursor-pointer disabled:opacity-50"
          >
            🔍 放大查看内部子目录
          </button>
        </div>
      </div>
    </div>
  </aside>
</template>
