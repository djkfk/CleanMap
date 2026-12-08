import type { ViewportBlock } from "../../types/ipc";

export interface TreemapRect {
  x: number;
  y: number;
  w: number;
  h: number;
  block: ViewportBlock;
  isAggregated: boolean;
  aggregatedCount: number;
}

const MICRO_RATIO_THRESHOLD = 0.0015;

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unitIdx = 0;
  while (value >= 1024 && unitIdx < units.length - 1) {
    value /= 1024;
    unitIdx++;
  }
  const fixed = unitIdx >= 3 ? 1 : unitIdx === 2 ? 1 : 0;
  return `${value.toFixed(fixed)} ${units[unitIdx]}`;
}

interface WeightedNode {
  block: ViewportBlock;
  area: number;
  isAggregated: boolean;
  aggregatedCount: number;
}

function worstAspectRatio(row: WeightedNode[], sideLength: number): number {
  if (row.length === 0 || sideLength <= 0) return Infinity;
  let sum = 0;
  let minA = Infinity;
  let maxA = 0;
  for (const n of row) {
    sum += n.area;
    if (n.area < minA) minA = n.area;
    if (n.area > maxA) maxA = n.area;
  }
  if (sum <= 0 || minA <= 0) return Infinity;
  const s2 = sideLength * sideLength;
  return Math.max((s2 * maxA) / (sum * sum), (sum * sum) / (s2 * minA));
}

function layoutRow(
  row: WeightedNode[],
  rx: number,
  ry: number,
  rw: number,
  rh: number,
  out: TreemapRect[]
): { nx: number; ny: number; nw: number; nh: number } {
  const rowArea = row.reduce((s, n) => s + n.area, 0);
  if (rowArea <= 0 || rw <= 0 || rh <= 0) {
    return { nx: rx, ny: ry, nw: rw, nh: rh };
  }

  const horizontalSplit = rw >= rh;
  if (horizontalSplit) {
    // 沿左侧放一竖条，宽度 = rowArea / rh
    const stripW = Math.min(rw, rowArea / rh);
    let cy = ry;
    for (let i = 0; i < row.length; i++) {
      const node = row[i];
      const h = i === row.length - 1 ? Math.max(0, ry + rh - cy) : node.area / stripW;
      out.push({
        x: rx,
        y: cy,
        w: stripW,
        h,
        block: node.block,
        isAggregated: node.isAggregated,
        aggregatedCount: node.aggregatedCount,
      });
      cy += h;
    }
    return { nx: rx + stripW, ny: ry, nw: Math.max(0, rw - stripW), nh: rh };
  } else {
    // 沿顶部放一横条，高度 = rowArea / rw
    const stripH = Math.min(rh, rowArea / rw);
    let cx = rx;
    for (let i = 0; i < row.length; i++) {
      const node = row[i];
      const w = i === row.length - 1 ? Math.max(0, rx + rw - cx) : node.area / stripH;
      out.push({
        x: cx,
        y: ry,
        w,
        h: stripH,
        block: node.block,
        isAggregated: node.isAggregated,
        aggregatedCount: node.aggregatedCount,
      });
      cx += w;
    }
    return { nx: rx, ny: ry + stripH, nw: rw, nh: Math.max(0, rh - stripH) };
  }
}

export function computeSquarifiedLayout(
  items: ViewportBlock[],
  x: number,
  y: number,
  w: number,
  h: number
): TreemapRect[] {
  if (w <= 0 || h <= 0) return [];
  const positive = items
    .filter((b) => b.diskSize > 0)
    .sort((a, b) => b.diskSize - a.diskSize);
  if (positive.length === 0) return [];

  const totalBytes = positive.reduce((s, b) => s + b.diskSize, 0);
  if (totalBytes <= 0) return [];

  const major: ViewportBlock[] = [];
  const micro: ViewportBlock[] = [];
  for (const b of positive) {
    if (b.diskSize / totalBytes < MICRO_RATIO_THRESHOLD && positive.length > 4) {
      micro.push(b);
    } else {
      major.push(b);
    }
  }

  const totalArea = w * h;
  const nodes: WeightedNode[] = major.map((b) => ({
    block: b,
    area: (b.diskSize / totalBytes) * totalArea,
    isAggregated: false,
    aggregatedCount: 1,
  }));

  if (micro.length === 1) {
    nodes.push({
      block: micro[0],
      area: (micro[0].diskSize / totalBytes) * totalArea,
      isAggregated: false,
      aggregatedCount: 1,
    });
  } else if (micro.length > 1) {
    const microBytes = micro.reduce((s, b) => s + b.diskSize, 0);
    nodes.push({
      block: {
        nodeId: -1,
        name: "other_micro_items",
        displayName: `📦 其他零碎项 (${micro.length} 项)`,
        vendor: "长尾零散项目合并",
        kind: "directory",
        diskSize: microBytes,
        riskLevel: { kind: "unknown" },
        canDrillDown: false,
        isReparsePoint: false,
        hasMigrationGuide: false,
      },
      area: (microBytes / totalBytes) * totalArea,
      isAggregated: true,
      aggregatedCount: micro.length,
    });
  }

  nodes.sort((a, b) => b.area - a.area);

  const out: TreemapRect[] = [];
  let rx = x;
  let ry = y;
  let rw = w;
  let rh = h;
  let currentRow: WeightedNode[] = [];

  for (const node of nodes) {
    const side = Math.min(rw, rh);
    if (currentRow.length === 0) {
      currentRow.push(node);
      continue;
    }
    const curWorst = worstAspectRatio(currentRow, side);
    const nextRow = [...currentRow, node];
    const nextWorst = worstAspectRatio(nextRow, side);
    if (nextWorst <= curWorst) {
      currentRow = nextRow;
    } else {
      const rem = layoutRow(currentRow, rx, ry, rw, rh, out);
      rx = rem.nx;
      ry = rem.ny;
      rw = rem.nw;
      rh = rem.nh;
      currentRow = [node];
    }
  }

  if (currentRow.length > 0) {
    layoutRow(currentRow, rx, ry, rw, rh, out);
  }

  return out;
}
