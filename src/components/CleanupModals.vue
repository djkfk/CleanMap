<script setup lang="ts">
import { tauriApi } from "../api/tauri";
import { formatBytes } from "../core/treemap/layout";
import { useCartStore } from "../stores/cartStore";
import { useScanStore } from "../stores/scanStore";

const scanStore = useScanStore();
const cartStore = useCartStore();

async function openRecycleBin() {
  try {
    await tauriApi.openSystemTool("recycle_bin");
  } catch (err) {
    scanStore.showToast(`无法打开回收站: ${String(err)}`);
  }
}

function formatTime(unixSecs: number): string {
  if (!unixSecs) return "-";
  return new Date(unixSecs * 1000).toLocaleString("zh-CN");
}
</script>

<template>
  <!-- 1. 清理执行中遮罩 -->
  <div
    v-if="scanStore.appState === 'cleaning'"
    class="fixed inset-0 z-50 bg-slate-900/45 flex items-center justify-center p-4"
  >
    <div class="bg-white rounded-2xl shadow-xl p-6 max-w-md w-full space-y-3 text-center">
      <div class="text-3xl">♻️</div>
      <h3 class="text-base font-bold text-slate-900">正在安全移入系统回收站...</h3>
      <p class="text-xs text-slate-600 truncate">
        {{ cartStore.cleanupProgress?.currentName || "正在调用 Windows 安全回收引擎..." }}
      </p>
      <div class="text-xs font-semibold text-emerald-700 tabular-nums">
        已安全移出 {{ formatBytes(cartStore.cleanupProgress?.freedBytesSoFar ?? 0) }}
      </div>
    </div>
  </div>

  <!-- 2. 五重防线预检弹窗 -->
  <div
    v-if="cartStore.precheckOpen && cartStore.precheckReport"
    class="fixed inset-0 z-40 bg-slate-900/45 flex items-center justify-center p-4"
  >
    <div class="bg-white rounded-2xl shadow-xl p-5 max-w-lg w-full space-y-4">
      <div class="flex items-center justify-between border-b border-slate-100 pb-2.5">
        <h3 class="text-base font-bold text-slate-900">🛡️ 清理前五重安全核验</h3>
        <button
          type="button"
          @click="cartStore.precheckOpen = false"
          class="text-slate-400 hover:text-slate-700 cursor-pointer"
        >
          ✕
        </button>
      </div>

      <div class="space-y-2 text-xs">
        <div class="flex justify-between py-1.5 border-b border-slate-100">
          <span class="text-slate-600">1. 硬编码禁区与软链接实时防穿透复核</span>
          <span class="font-semibold text-emerald-700">✓ 全部通过</span>
        </div>
        <div class="flex justify-between py-1.5 border-b border-slate-100">
          <span class="text-slate-600">2. Windows 系统回收站保护开关</span>
          <span
            :class="
              cartStore.precheckReport.status === 'recycleBinDisabled'
                ? 'font-semibold text-rose-700'
                : 'font-semibold text-emerald-700'
            "
          >
            {{
              cartStore.precheckReport.status === "recycleBinDisabled"
                ? "✕ 已关闭 (将永久删除)"
                : "✓ 已开启"
            }}
          </span>
        </div>
        <div class="flex justify-between py-1.5 border-b border-slate-100">
          <span class="text-slate-600">3. 本次预计安全移入总体积（已去重 {{ cartStore.precheckReport.dedupedItems.length }} 项）</span>
          <span class="font-bold text-slate-900 tabular-nums">
            {{ formatBytes(cartStore.precheckReport.totalRequestedBytes) }}
          </span>
        </div>
        <div class="flex justify-between py-1.5">
          <span class="text-slate-600">4. 当前分区回收站剩余安全配额</span>
          <span class="font-semibold text-blue-700 tabular-nums">
            {{ formatBytes(cartStore.precheckReport.availableQuotaBytes) }} /
            {{ formatBytes(cartStore.precheckReport.recycleBinMaxBytes) }}
          </span>
        </div>
      </div>

      <div
        :class="[
          'rounded-lg p-3 text-xs leading-relaxed',
          cartStore.precheckReport.status === 'ready'
            ? 'bg-emerald-50 text-emerald-900 border border-emerald-200'
            : 'bg-amber-50 text-amber-950 border border-amber-200',
        ]"
      >
        {{ cartStore.precheckReport.message }}
      </div>

      <div class="flex flex-wrap justify-end gap-2 pt-1">
        <button
          type="button"
          @click="cartStore.precheckOpen = false"
          class="rounded-lg border border-slate-300 px-3.5 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 cursor-pointer"
        >
          取消
        </button>

        <button
          v-if="cartStore.precheckReport.status === 'ready'"
          type="button"
          @click="cartStore.confirmExecuteCleanup()"
          class="rounded-lg bg-emerald-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 cursor-pointer"
        >
          ✓ 确认安全移入回收站
        </button>

        <template v-else-if="cartStore.precheckReport.status === 'exceedsQuotaCanBatch'">
          <button
            type="button"
            @click="openRecycleBin"
            class="rounded-lg border border-blue-300 bg-blue-50 px-3 py-1.5 text-xs font-medium text-blue-800 hover:bg-blue-100 cursor-pointer"
          >
            ♻️ 先打开回收站清空旧垃圾
          </button>
          <button
            type="button"
            @click="
              cartStore.confirmExecuteCleanup(cartStore.precheckReport.availableQuotaBytes)
            "
            class="rounded-lg bg-emerald-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 cursor-pointer"
          >
            📦 按安全配额分批移入（本轮 {{ formatBytes(cartStore.precheckReport.plannedBatchBytes) }}）
          </button>
        </template>

        <button
          v-else-if="cartStore.precheckReport.status === 'exceedsQuotaEmptyFirst'"
          type="button"
          @click="openRecycleBin"
          class="rounded-lg bg-blue-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-blue-700 cursor-pointer"
        >
          ♻️ 打开系统回收站清空旧垃圾
        </button>
      </div>
    </div>
  </div>

  <!-- 3. 🟡 单项二次确认弹窗 -->
  <div
    v-if="cartStore.yellowConfirmNode"
    class="fixed inset-0 z-40 bg-slate-900/45 flex items-center justify-center p-4"
  >
    <div class="bg-white rounded-2xl shadow-xl p-5 max-w-md w-full space-y-3.5">
      <h3 class="text-base font-bold text-amber-900">⚠️ 谨慎项目二次确认</h3>
      <p class="text-xs text-slate-700 leading-relaxed">
        您正在准备将 <strong>{{ cartStore.yellowConfirmNode.semantic.displayName }}</strong>（
        <span class="font-semibold">{{ formatBytes(cartStore.yellowConfirmNode.diskSize) }}</span>
        ）移入系统回收站。
      </p>
      <div class="rounded bg-slate-50 border border-slate-200 p-2 text-[11px] font-mono text-slate-600 break-all">
        {{ cartStore.yellowConfirmNode.fullPath }}
      </div>
      <p class="text-xs text-amber-800">
        {{ cartStore.yellowConfirmNode.semantic.impactOfDelete }}
      </p>
      <div class="flex justify-end gap-2 pt-1">
        <button
          type="button"
          @click="cartStore.yellowConfirmNode = null"
          class="rounded-lg border border-slate-300 px-3.5 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 cursor-pointer"
        >
          再想想
        </button>
        <button
          type="button"
          @click="cartStore.confirmYellowSingleRecycle()"
          class="rounded-lg bg-amber-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-amber-700 cursor-pointer"
        >
          确认移入回收站
        </button>
      </div>
    </div>
  </div>

  <!-- 4. 清理战报弹窗 -->
  <div
    v-if="cartStore.battleReportOpen && cartStore.battleReport"
    class="fixed inset-0 z-40 bg-slate-900/45 flex items-center justify-center p-4"
  >
    <div class="bg-white rounded-2xl shadow-xl p-6 max-w-md w-full space-y-4">
      <div class="text-center space-y-1">
        <div class="text-3xl">🎉</div>
        <h3 class="text-lg font-bold text-slate-900">安全清理已完成！</h3>
        <div class="text-2xl font-extrabold text-emerald-600 tabular-nums">
          已安全移入回收站 {{ formatBytes(cartStore.battleReport.freedBytes) }}
        </div>
      </div>

      <div class="space-y-1.5 text-xs">
        <div
          v-if="cartStore.battleReport.skippedLockedBytes > 0"
          class="rounded-lg bg-amber-50 border border-amber-200 px-3 py-2 text-amber-900"
        >
          另有 <strong>{{ formatBytes(cartStore.battleReport.skippedLockedBytes) }}</strong> 因对应软件正在运行占用已自动无感跳过。
        </div>
        <div
          v-if="cartStore.battleReport.skippedDeniedBytes > 0"
          class="rounded-lg bg-slate-50 border border-slate-200 px-3 py-2 text-slate-700"
        >
          另有 <strong>{{ formatBytes(cartStore.battleReport.skippedDeniedBytes) }}</strong> 因系统特殊权限保护已自动跳过。
        </div>
      </div>

      <div class="rounded-lg bg-blue-50 border border-blue-200 p-3 text-xs text-blue-900 leading-relaxed">
        💡 <strong>温馨提示：</strong>所有文件已暂存至桌面【回收站】（反映在顶部容量条蓝色段）。电脑正常使用几天确认无异常后，清空回收站即可真正腾出可用空间。
      </div>

      <div class="flex justify-end gap-2">
        <button
          type="button"
          @click="openRecycleBin"
          class="rounded-lg border border-blue-300 bg-blue-50 px-3.5 py-1.5 text-xs font-medium text-blue-800 hover:bg-blue-100 cursor-pointer"
        >
          ♻️ 打开系统回收站
        </button>
        <button
          type="button"
          @click="cartStore.battleReportOpen = false"
          class="rounded-lg bg-emerald-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 cursor-pointer"
        >
          我知道了
        </button>
      </div>
    </div>
  </div>

  <!-- 5. 本地历史审计记录弹窗 -->
  <div
    v-if="cartStore.historyOpen"
    class="fixed inset-0 z-40 bg-slate-900/45 flex items-center justify-center p-4"
  >
    <div class="bg-white rounded-2xl shadow-xl p-5 max-w-xl w-full max-h-[80vh] flex flex-col space-y-3">
      <div class="flex items-center justify-between border-b border-slate-100 pb-2">
        <h3 class="text-base font-bold text-slate-900">📜 本地清理历史审计记录</h3>
        <button
          type="button"
          @click="cartStore.historyOpen = false"
          class="text-slate-400 hover:text-slate-700 cursor-pointer"
        >
          ✕
        </button>
      </div>

      <div v-if="cartStore.auditHistory.length === 0" class="py-10 text-center text-xs text-slate-500">
        暂无历史清理记录。
      </div>
      <ul v-else class="overflow-y-auto divide-y divide-slate-100 space-y-1">
        <li v-for="(rec, idx) in cartStore.auditHistory" :key="idx" class="py-2.5 text-xs space-y-1">
          <div class="flex items-center justify-between">
            <span class="font-semibold text-slate-800">{{ formatTime(rec.timestampUtc) }}</span>
            <span class="font-bold text-emerald-700 tabular-nums">
              释放 {{ formatBytes(rec.freedBytes) }}
            </span>
          </div>
          <div v-if="rec.skippedLockedBytes > 0" class="text-amber-700">
            占用跳过 {{ formatBytes(rec.skippedLockedBytes) }}
          </div>
          <div class="text-[11px] text-slate-500 font-mono truncate">
            {{ rec.paths.join(" ; ") }}
          </div>
        </li>
      </ul>
    </div>
  </div>
</template>
