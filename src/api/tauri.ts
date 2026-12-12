import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AiConfigView,
  AiConnectionTestResult,
  AppContext,
  AuditRecord,
  CleanCandidateItem,
  CleanupBattleReport,
  CleanupProgressPayload,
  L2BatchUpdatedPayload,
  NodeWikiDetail,
  PrecheckReport,
  SanitizedDirFeatures,
  SaveAiConfigInput,
  ScanCompletedPayload,
  ScanProgressPayload,
  SystemToolKind,
  ViewportPayload,
} from "../types/ipc";

export const IPC_COMMANDS = {
  getAppContext: "get_app_context",
  requestElevationRestart: "request_elevation_restart",
  startScan: "start_scan",
  cancelScan: "cancel_scan",
  getTreemapViewport: "get_treemap_viewport",
  getNodeDetail: "get_node_detail",
  getAllGreenCandidates: "get_all_green_candidates",
  openInExplorer: "open_in_explorer",
  openSystemTool: "open_system_tool",
  precheckCleanup: "precheck_cleanup",
  executeRecycleCleanup: "execute_recycle_cleanup",
  recycleSingleYellowNode: "recycle_single_yellow_node",
  getCleanupHistory: "get_cleanup_history",
  getAiConfig: "get_ai_config",
  saveAiConfig: "save_ai_config",
  testAiConnection: "test_ai_connection",
  getNodeSanitizedFeatures: "get_node_sanitized_features",
  analyzeNodeWithAi: "analyze_node_with_ai",
} as const;

export const IPC_EVENTS = {
  scanProgress: "scan:progress",
  scanCompleted: "scan:completed",
  l2BatchUpdated: "l2:batch_updated",
  cleanupProgress: "cleanup:progress",
} as const;

export const tauriApi = {
  getAppContext: () => invoke<AppContext>(IPC_COMMANDS.getAppContext),
  requestElevationRestart: () => invoke<boolean>(IPC_COMMANDS.requestElevationRestart),
  startScan: (rootPath: string) => invoke<{ scanId: number }>(IPC_COMMANDS.startScan, { rootPath }),
  cancelScan: (scanId: number) => invoke<void>(IPC_COMMANDS.cancelScan, { scanId }),
  getTreemapViewport: (focusNodeId: number) =>
    invoke<ViewportPayload>(IPC_COMMANDS.getTreemapViewport, { focusNodeId }),
  getNodeDetail: (nodeId: number) =>
    invoke<NodeWikiDetail>(IPC_COMMANDS.getNodeDetail, { nodeId }),
  getAllGreenCandidates: () =>
    invoke<CleanCandidateItem[]>(IPC_COMMANDS.getAllGreenCandidates),
  openInExplorer: (nodeId: number) =>
    invoke<void>(IPC_COMMANDS.openInExplorer, { nodeId }),
  openSystemTool: (kind: SystemToolKind) =>
    invoke<void>(IPC_COMMANDS.openSystemTool, { kind }),
  precheckCleanup: (nodeIds: number[]) =>
    invoke<PrecheckReport>(IPC_COMMANDS.precheckCleanup, { nodeIds }),
  executeRecycleCleanup: (nodeIds: number[], batchLimitBytes?: number) =>
    invoke<CleanupBattleReport>(IPC_COMMANDS.executeRecycleCleanup, {
      nodeIds,
      batchLimitBytes: batchLimitBytes ?? null,
    }),
  recycleSingleYellowNode: (nodeId: number) =>
    invoke<CleanupBattleReport>(IPC_COMMANDS.recycleSingleYellowNode, { nodeId }),
  getCleanupHistory: (limit: number) =>
    invoke<AuditRecord[]>(IPC_COMMANDS.getCleanupHistory, { limit }),
  getAiConfig: () => invoke<AiConfigView>(IPC_COMMANDS.getAiConfig),
  saveAiConfig: (input: SaveAiConfigInput) =>
    invoke<AiConfigView>(IPC_COMMANDS.saveAiConfig, { input }),
  testAiConnection: (input: SaveAiConfigInput) =>
    invoke<AiConnectionTestResult>(IPC_COMMANDS.testAiConnection, { input }),
  getNodeSanitizedFeatures: (nodeId: number) =>
    invoke<SanitizedDirFeatures>(IPC_COMMANDS.getNodeSanitizedFeatures, { nodeId }),
  analyzeNodeWithAi: (nodeId: number, forceRefresh = false) =>
    invoke<NodeWikiDetail>(IPC_COMMANDS.analyzeNodeWithAi, { nodeId, forceRefresh }),

  onScanProgress: (cb: (payload: ScanProgressPayload) => void): Promise<UnlistenFn> =>
    listen<ScanProgressPayload>(IPC_EVENTS.scanProgress, (e) => cb(e.payload)),
  onScanCompleted: (cb: (payload: ScanCompletedPayload) => void): Promise<UnlistenFn> =>
    listen<ScanCompletedPayload>(IPC_EVENTS.scanCompleted, (e) => cb(e.payload)),
  onL2BatchUpdated: (cb: (payload: L2BatchUpdatedPayload) => void): Promise<UnlistenFn> =>
    listen<L2BatchUpdatedPayload>(IPC_EVENTS.l2BatchUpdated, (e) => cb(e.payload)),
  onCleanupProgress: (cb: (payload: CleanupProgressPayload) => void): Promise<UnlistenFn> =>
    listen<CleanupProgressPayload>(IPC_EVENTS.cleanupProgress, (e) => cb(e.payload)),
};
