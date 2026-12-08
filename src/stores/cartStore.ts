import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { tauriApi } from "../api/tauri";
import type {
  AuditRecord,
  CleanCandidateItem,
  CleanupBattleReport,
  CleanupProgressPayload,
  NodeWikiDetail,
  PrecheckReport,
  RiskLevel,
} from "../types/ipc";
import { useScanStore } from "./scanStore";

export const useCartStore = defineStore("cart", () => {
  const items = ref<CleanCandidateItem[]>([]);
  const detailDrawerOpen = ref(false);
  const precheckOpen = ref(false);
  const precheckReport = ref<PrecheckReport | null>(null);
  const battleReportOpen = ref(false);
  const battleReport = ref<CleanupBattleReport | null>(null);
  const historyOpen = ref(false);
  const auditHistory = ref<AuditRecord[]>([]);
  const cleanupProgress = ref<CleanupProgressPayload | null>(null);
  const yellowConfirmNode = ref<NodeWikiDetail | null>(null);
  const busy = ref(false);

  const itemIdsSet = computed(() => new Set(items.value.map((i) => i.nodeId)));
  const totalBytes = computed(() =>
    items.value.reduce((sum, i) => sum + i.diskSize, 0)
  );

  function isInCart(nodeId: number): boolean {
    return itemIdsSet.value.has(nodeId);
  }

  function toggleGreenItem(item: CleanCandidateItem, riskLevel: RiskLevel) {
    // 纯绿购物车安全隔离铁律：拒绝任何非 green 节点入车
    if (riskLevel.kind !== "green") {
      return;
    }
    const idx = items.value.findIndex((i) => i.nodeId === item.nodeId);
    if (idx >= 0) {
      items.value.splice(idx, 1);
      if (items.value.length === 0) {
        detailDrawerOpen.value = false;
      }
    } else {
      items.value.push(item);
    }
  }

  function removeFromCart(nodeId: number) {
    items.value = items.value.filter((i) => i.nodeId !== nodeId);
    if (items.value.length === 0) {
      detailDrawerOpen.value = false;
    }
  }

  function clearCart() {
    items.value = [];
    detailDrawerOpen.value = false;
  }

  async function toggleAllGreen() {
    const scanStore = useScanStore();
    if (!scanStore.canTriggerCleanup) return;
    const candidates = await tauriApi.getAllGreenCandidates();
    if (candidates.length === 0) {
      scanStore.showToast("暂无剩余安全缓存");
      return;
    }
    const allSelected = candidates.every((c) => itemIdsSet.value.has(c.nodeId));
    if (allSelected) {
      clearCart();
      scanStore.showToast("已取消全选安全缓存");
    } else {
      items.value = candidates;
      scanStore.showToast(`已勾选全部 ${candidates.length} 项安全缓存`);
    }
  }

  async function openPrecheck() {
    if (items.value.length === 0) return;
    const scanStore = useScanStore();
    if (!scanStore.canTriggerCleanup) return;
    busy.value = true;
    try {
      const report = await tauriApi.precheckCleanup(
        items.value.map((i) => i.nodeId)
      );
      precheckReport.value = report;
      precheckOpen.value = true;
    } catch (err) {
      scanStore.showToast(`安全预检未通过: ${String(err)}`);
    } finally {
      busy.value = false;
    }
  }

  async function confirmExecuteCleanup(batchLimitBytes?: number) {
    const scanStore = useScanStore();
    if (items.value.length === 0) return;
    precheckOpen.value = false;
    detailDrawerOpen.value = false;
    scanStore.appState = "cleaning";
    cleanupProgress.value = null;

    let unlisten: (() => void) | null = null;
    try {
      unlisten = await tauriApi.onCleanupProgress((p) => {
        cleanupProgress.value = p;
      });
    } catch {
      // ignore
    }

    try {
      const report = await tauriApi.executeRecycleCleanup(
        items.value.map((i) => i.nodeId),
        batchLimitBytes
      );
      if (batchLimitBytes === undefined) {
        clearCart();
      } else {
        // 分批清理后从购物车移除已清空或重同步绿项
        const remainingGreens = await tauriApi.getAllGreenCandidates();
        const greenMap = new Map(remainingGreens.map((g) => [g.nodeId, g]));
        items.value = items.value
          .map((it) => greenMap.get(it.nodeId))
          .filter((x): x is CleanCandidateItem => Boolean(x));
      }
      battleReport.value = report;
      battleReportOpen.value = true;
      await scanStore.refreshAfterCleanup(report.updatedDrives);
    } catch (err) {
      scanStore.appState = "browsing";
      scanStore.showToast(`清理失败: ${String(err)}`);
    } finally {
      cleanupProgress.value = null;
      if (unlisten) unlisten();
    }
  }

  function requestYellowConfirm(detail: NodeWikiDetail) {
    if (
      detail.semantic.riskLevel.kind !== "yellow" ||
      detail.semantic.riskLevel.action !== "confirmRecycle"
    ) {
      return;
    }
    yellowConfirmNode.value = detail;
  }

  async function confirmYellowSingleRecycle() {
    const target = yellowConfirmNode.value;
    if (!target) return;
    yellowConfirmNode.value = null;
    const scanStore = useScanStore();
    scanStore.appState = "cleaning";
    try {
      const report = await tauriApi.recycleSingleYellowNode(target.nodeId);
      battleReport.value = report;
      battleReportOpen.value = true;
      await scanStore.refreshAfterCleanup(report.updatedDrives);
    } catch (err) {
      scanStore.appState = "browsing";
      scanStore.showToast(`移入回收站失败: ${String(err)}`);
    }
  }

  async function loadHistory(limit = 30) {
    try {
      auditHistory.value = await tauriApi.getCleanupHistory(limit);
      historyOpen.value = true;
    } catch {
      auditHistory.value = [];
      historyOpen.value = true;
    }
  }

  return {
    items,
    itemIdsSet,
    totalBytes,
    detailDrawerOpen,
    precheckOpen,
    precheckReport,
    battleReportOpen,
    battleReport,
    historyOpen,
    auditHistory,
    cleanupProgress,
    yellowConfirmNode,
    busy,
    isInCart,
    toggleGreenItem,
    removeFromCart,
    clearCart,
    toggleAllGreen,
    openPrecheck,
    confirmExecuteCleanup,
    requestYellowConfirm,
    confirmYellowSingleRecycle,
    loadHistory,
  };
});
