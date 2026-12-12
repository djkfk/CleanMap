import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { tauriApi } from "../api/tauri";
import { useCartStore } from "./cartStore";
import type {
  AiConfigView,
  AiConnectionTestResult,
  DriveBrief,
  L2BatchUpdatedPayload,
  NodeWikiDetail,
  SaveAiConfigInput,
  ScanCompletedPayload,
  ScanProgressPayload,
  ViewportPayload,
} from "../types/ipc";

export type AppState = "idle" | "scanning" | "browsing" | "cleaning";

function defaultAiConfigView(): AiConfigView {
  return {
    enabled: true,
    isConfigured: false,
    providerPreset: "deepseek",
    baseUrl: "https://api.deepseek.com/v1",
    model: "deepseek-chat",
    hasApiKey: false,
    maskedApiKey: "",
    timeoutSecs: 25,
  };
}

export const useScanStore = defineStore("scan", () => {
  const appState = ref<AppState>("idle");
  const isElevated = ref(false);
  const drives = ref<DriveBrief[]>([]);
  const selectedTargetPath = ref("C:\\");
  const activeScanId = ref<number | null>(null);
  const scanProgress = ref<ScanProgressPayload | null>(null);
  const lastScanSummary = ref<ScanCompletedPayload | null>(null);
  const viewport = ref<ViewportPayload | null>(null);
  const focusStack = ref<number[]>([]);
  const selectedNodeId = ref<number | null>(null);
  const selectedNodeDetail = ref<NodeWikiDetail | null>(null);
  const allGreenCount = ref(0);
  const toastMessage = ref<string | null>(null);
  const detailLoading = ref(false);
  const aiConfig = ref<AiConfigView>(defaultAiConfigView());
  const aiSettingsOpen = ref(false);
  const aiAnalyzingNodeId = ref<number | null>(null);

  const canTriggerScan = computed(
    () => appState.value !== "scanning" && appState.value !== "cleaning"
  );
  const canTriggerCleanup = computed(() => appState.value === "browsing");
  const canCancelScan = computed(() => appState.value === "scanning");
  const canGoBack = computed(
    () => appState.value === "browsing" && focusStack.value.length > 1
  );

  const activeDrive = computed<DriveBrief | null>(() => {
    if (drives.value.length === 0) return null;
    const upper = selectedTargetPath.value.slice(0, 2).toUpperCase();
    return (
      drives.value.find((d) => d.rootPath.toUpperCase().startsWith(upper)) ??
      drives.value[0]
    );
  });

  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  function showToast(msg: string, durationMs = 3200) {
    toastMessage.value = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastMessage.value = null;
    }, durationMs);
  }

  let unlistenHandles: Array<() => void> = [];

  async function initContext() {
    try {
      const ctx = await tauriApi.getAppContext();
      isElevated.value = ctx.isElevated;
      drives.value = ctx.drives;
      if (ctx.drives.length > 0) {
        const cDrive = ctx.drives.find((d) =>
          d.rootPath.toUpperCase().startsWith("C:")
        );
        selectedTargetPath.value = (cDrive ?? ctx.drives[0]).rootPath;
      }
    } catch {
      // ignore in non-tauri test env
    }

    for (const u of unlistenHandles) u();
    unlistenHandles = [];

    try {
      const u1 = await tauriApi.onScanProgress((p) => handleScanProgress(p));
      const u2 = await tauriApi.onScanCompleted((p) => void handleScanCompleted(p));
      const u3 = await tauriApi.onL2BatchUpdated((p) => handleL2BatchUpdated(p));
      unlistenHandles.push(u1, u2, u3);
    } catch {
      // ignore in non-tauri test env
    }

    await loadAiConfig();
  }

  async function loadAiConfig() {
    try {
      aiConfig.value = await tauriApi.getAiConfig();
    } catch {
      // ignore in non-tauri test env
    }
  }

  function openAiSettings() {
    aiSettingsOpen.value = true;
  }

  async function saveAiConfig(input: SaveAiConfigInput): Promise<AiConfigView> {
    const saved = await tauriApi.saveAiConfig(input);
    aiConfig.value = saved;
    showToast("AI 大模型配置已加密保存");
    return saved;
  }

  async function testAiConnection(
    input: SaveAiConfigInput
  ): Promise<AiConnectionTestResult> {
    return tauriApi.testAiConnection(input);
  }

  async function analyzeNodeWithAi(nodeId: number, forceRefresh = false) {
    if (!aiConfig.value.enabled) {
      showToast("AI 目录顾问已关闭，请在顶部【AI 设置】中开启");
      return;
    }
    if (!aiConfig.value.isConfigured) {
      aiSettingsOpen.value = true;
      showToast("请先在 AI 设置中配置大模型接口与模型");
      return;
    }
    if (aiAnalyzingNodeId.value !== null) {
      return;
    }
    aiAnalyzingNodeId.value = nodeId;
    try {
      const updated = await tauriApi.analyzeNodeWithAi(nodeId, forceRefresh);
      if (selectedNodeId.value === nodeId) {
        selectedNodeDetail.value = updated;
      }
      if (viewport.value) {
        try {
          viewport.value = await tauriApi.getTreemapViewport(
            viewport.value.focusNodeId
          );
        } catch {
          // ignore viewport refresh failure
        }
      }
      showToast("✨ AI 目录用途分析完成");
    } catch (err) {
      showToast(`AI 分析失败：${String(err)}`, 5000);
    } finally {
      aiAnalyzingNodeId.value = null;
    }
  }

  async function requestElevation() {
    try {
      const accepted = await tauriApi.requestElevationRestart();
      if (!accepted) {
        showToast("已取消提权，继续以当前权限运行");
      }
    } catch (err) {
      showToast(`重新提权失败: ${String(err)}`);
    }
  }

  async function startScan(targetPath?: string) {
    if (!canTriggerScan.value) return;
    const target = (targetPath ?? selectedTargetPath.value).trim();
    if (!target) return;
    useCartStore().clearCart();
    selectedTargetPath.value = target;
    scanProgress.value = null;
    appState.value = "scanning";
    try {
      const res = await tauriApi.startScan(target);
      activeScanId.value = res.scanId;
    } catch (err) {
      appState.value = viewport.value ? "browsing" : "idle";
      showToast(`启动扫描失败: ${String(err)}`);
    }
  }

  async function cancelScan() {
    if (activeScanId.value !== null) {
      try {
        await tauriApi.cancelScan(activeScanId.value);
      } catch {
        // ignore
      }
    }
    activeScanId.value = null;
    scanProgress.value = null;
    appState.value = viewport.value ? "browsing" : "idle";
    showToast("已中止扫描");
  }

  function handleScanProgress(payload: ScanProgressPayload) {
    if (appState.value !== "scanning") return;
    scanProgress.value = payload;
  }

  async function refreshGreenCount() {
    try {
      const greens = await tauriApi.getAllGreenCandidates();
      allGreenCount.value = greens.length;
    } catch {
      allGreenCount.value = 0;
    }
  }

  async function loadViewport(focusNodeId: number, pushStack = false) {
    const vp = await tauriApi.getTreemapViewport(focusNodeId);
    viewport.value = vp;
    if (pushStack) {
      if (focusStack.value[focusStack.value.length - 1] !== focusNodeId) {
        focusStack.value = [...focusStack.value, focusNodeId];
      }
    } else {
      focusStack.value = vp.breadcrumbs.map((b) => b.nodeId);
    }
    if (vp.blocks.length > 0) {
      const recommended =
        vp.blocks.find((b) => b.riskLevel.kind === "green") ?? vp.blocks[0];
      await selectNode(recommended.nodeId);
    } else {
      selectedNodeId.value = null;
      selectedNodeDetail.value = null;
    }
  }

  async function handleScanCompleted(payload: ScanCompletedPayload) {
    useCartStore().clearCart();
    lastScanSummary.value = payload;
    scanProgress.value = null;
    appState.value = "browsing";
    focusStack.value = [payload.rootNodeId];
    await loadViewport(payload.rootNodeId, false);
    await refreshGreenCount();
    const sec = (payload.durationMs / 1000).toFixed(1);
    showToast(`扫描完成（耗时 ${sec} 秒，识别率 ${payload.l1CoveragePercent}%）`, 4500);
  }

  function handleL2BatchUpdated(payload: L2BatchUpdatedPayload) {
    if (viewport.value) {
      const map = new Map(payload.updatedNodes.map((u) => [u.nodeId, u]));
      viewport.value = {
        ...viewport.value,
        blocks: viewport.value.blocks.map((b) => {
          const hit = map.get(b.nodeId);
          if (!hit) return b;
          return {
            ...b,
            displayName: hit.displayName,
            vendor: hit.vendor,
            riskLevel: hit.riskLevel,
          };
        }),
      };
    }
    if (
      selectedNodeId.value !== null &&
      payload.updatedNodes.some((u) => u.nodeId === selectedNodeId.value)
    ) {
      void selectNode(selectedNodeId.value);
    }
  }

  async function selectNode(nodeId: number) {
    if (nodeId < 0) return;
    selectedNodeId.value = nodeId;
    detailLoading.value = true;
    try {
      selectedNodeDetail.value = await tauriApi.getNodeDetail(nodeId);
    } catch {
      selectedNodeDetail.value = null;
    } finally {
      detailLoading.value = false;
    }
  }

  async function drillDown(nodeId: number) {
    if (appState.value !== "browsing" || nodeId < 0) return;
    const block = viewport.value?.blocks.find((b) => b.nodeId === nodeId);
    if (block && !block.canDrillDown) {
      showToast("已是最小业务单元，无需继续展开");
      return;
    }
    await loadViewport(nodeId, true);
  }

  async function goBack() {
    if (!canGoBack.value) return;
    const nextStack = focusStack.value.slice(0, -1);
    const targetId = nextStack[nextStack.length - 1];
    focusStack.value = nextStack;
    await loadViewport(targetId, false);
  }

  async function goRoot() {
    if (appState.value !== "browsing" || focusStack.value.length === 0) return;
    const rootId = focusStack.value[0];
    focusStack.value = [rootId];
    await loadViewport(rootId, false);
  }

  async function jumpBreadcrumb(nodeId: number) {
    if (appState.value !== "browsing") return;
    const idx = focusStack.value.indexOf(nodeId);
    if (idx >= 0) {
      focusStack.value = focusStack.value.slice(0, idx + 1);
    }
    await loadViewport(nodeId, false);
  }

  async function refreshAfterCleanup(updatedDrives: DriveBrief[]) {
    if (updatedDrives.length > 0) {
      drives.value = updatedDrives;
    }
    appState.value = "browsing";
    const currentFocus =
      focusStack.value[focusStack.value.length - 1] ??
      viewport.value?.focusNodeId ??
      0;
    await loadViewport(currentFocus, false);
    await refreshGreenCount();
  }

  return {
    appState,
    isElevated,
    drives,
    selectedTargetPath,
    activeScanId,
    scanProgress,
    lastScanSummary,
    viewport,
    focusStack,
    selectedNodeId,
    selectedNodeDetail,
    allGreenCount,
    toastMessage,
    detailLoading,
    aiConfig,
    aiSettingsOpen,
    aiAnalyzingNodeId,
    canTriggerScan,
    canTriggerCleanup,
    canCancelScan,
    canGoBack,
    activeDrive,
    showToast,
    initContext,
    loadAiConfig,
    openAiSettings,
    saveAiConfig,
    testAiConnection,
    analyzeNodeWithAi,
    requestElevation,
    startScan,
    cancelScan,
    handleScanProgress,
    handleScanCompleted,
    handleL2BatchUpdated,
    selectNode,
    drillDown,
    goBack,
    goRoot,
    jumpBreadcrumb,
    refreshAfterCleanup,
    refreshGreenCount,
  };
});
