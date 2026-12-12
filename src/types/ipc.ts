export type YellowAction = "guideOnly" | "systemCleanTool" | "confirmRecycle";

export type RiskLevel =
  | { kind: "red" }
  | { kind: "recycleBin" }
  | { kind: "yellow"; action: YellowAction }
  | { kind: "green" }
  | { kind: "unknown" };

export type NodeKind = "directory" | "largeFile" | "virtualUnaccounted";

export type SemanticSource =
  | "l1Builtin"
  | "l1Fingerprint"
  | "l2Registry"
  | "l2PeSignature"
  | "l3Ai"
  | "unclassified"
  | "systemVirtual";

export type AiAdviceLevel =
  | "safeCache"
  | "cautionData"
  | "coreSystem"
  | "unknown";

export interface SemanticInfo {
  displayName: string;
  vendor: string | null;
  source: SemanticSource;
  riskLevel: RiskLevel;
  whatIsIt: string;
  impactOfDelete: string;
  migrationGuideSlug: string | null;
  isSuspectedResidual: boolean;
  ruleId: string | null;
  aiAdviceLevel?: AiAdviceLevel | null;
}

export interface SanitizedDirFeatures {
  maskedRelPath: string;
  totalSizeBytes: number;
  fileCount: number;
  childDirNames: string[];
  topExtensions: Array<[string, number]>;
  peCompany: string | null;
  peProduct: string | null;
  daysSinceModified: number;
}

export interface AiConfigView {
  enabled: boolean;
  isConfigured: boolean;
  providerPreset: string;
  baseUrl: string;
  model: string;
  hasApiKey: boolean;
  maskedApiKey: string;
  timeoutSecs: number;
}

export interface SaveAiConfigInput {
  enabled: boolean;
  providerPreset: string;
  baseUrl: string;
  model: string;
  apiKey: string | null;
  timeoutSecs: number | null;
}

export interface AiConnectionTestResult {
  latencyMs: number;
  modelEcho: string;
}

export interface DriveBrief {
  rootPath: string;
  label: string;
  totalBytes: number;
  usedBytes: number;
  recycleBinBytes: number;
  freeBytes: number;
}

export interface AppContext {
  isElevated: boolean;
  drives: DriveBrief[];
}

export interface ViewportBlock {
  nodeId: number;
  name: string;
  displayName: string;
  vendor: string | null;
  kind: NodeKind;
  diskSize: number;
  riskLevel: RiskLevel;
  canDrillDown: boolean;
  isReparsePoint: boolean;
  hasMigrationGuide: boolean;
}

export interface BreadcrumbItem {
  nodeId: number;
  label: string;
}

export interface ViewportPayload {
  focusNodeId: number;
  totalFocusBytes: number;
  breadcrumbs: BreadcrumbItem[];
  blocks: ViewportBlock[];
}

export interface ExtStat {
  ext: string;
  permille: number;
}

export interface NodeWikiDetail {
  nodeId: number;
  name: string;
  fullPath: string;
  kind: NodeKind;
  diskSize: number;
  usedPercent: number;
  fileCount: number;
  latestMtime: number;
  isReparsePoint: boolean;
  canDrillDown: boolean;
  semantic: SemanticInfo;
  topExts: ExtStat[];
}

export interface CleanCandidateItem {
  nodeId: number;
  displayName: string;
  fullPath: string;
  diskSize: number;
}

export type PrecheckStatus =
  | "ready"
  | "recycleBinDisabled"
  | "exceedsQuotaCanBatch"
  | "exceedsQuotaEmptyFirst"
  | "blockedByGuard";

export interface PrecheckReport {
  status: PrecheckStatus;
  dedupedItems: CleanCandidateItem[];
  totalRequestedBytes: number;
  recycleBinMaxBytes: number;
  recycleBinUsedBytes: number;
  availableQuotaBytes: number;
  plannedBatchBytes: number;
  plannedBatchPaths: string[];
  message: string;
}

export interface CleanupBattleReport {
  freedBytes: number;
  skippedLockedBytes: number;
  skippedDeniedBytes: number;
  movedItemsCount: number;
  updatedDrives: DriveBrief[];
  skippedNotes: string[];
}

export interface AuditRecord {
  timestampUtc: number;
  freedBytes: number;
  skippedLockedBytes: number;
  skippedDeniedBytes: number;
  paths: string[];
}

export interface ScanProgressPayload {
  scanId: number;
  scannedFiles: number;
  scannedBytes: number;
  totalUsedBytes: number;
  percent: number;
  elapsedMs: number;
  currentHintPath: string;
}

export interface ScanCompletedPayload {
  scanId: number;
  rootNodeId: number;
  totalScannedBytes: number;
  totalFiles: number;
  durationMs: number;
  l1MatchedCount: number;
  l1CoveragePercent: number;
}

export interface L2BatchUpdatedItem {
  nodeId: number;
  displayName: string;
  vendor: string | null;
  riskLevel: RiskLevel;
}

export interface L2BatchUpdatedPayload {
  updatedNodes: L2BatchUpdatedItem[];
}

export interface CleanupProgressPayload {
  currentIndex: number;
  totalCount: number;
  currentName: string;
  freedBytesSoFar: number;
}

export type SystemToolKind = "recycle_bin" | "disk_cleanup";
