import { describe, expect, it } from "vitest";
import { computeSquarifiedLayout } from "./layout";
import type { ViewportBlock } from "../../types/ipc";

function makeBlock(id: number, diskSize: number): ViewportBlock {
  return {
    nodeId: id,
    name: `dir_${id}`,
    displayName: `目录 ${id}`,
    vendor: null,
    kind: "directory",
    diskSize,
    riskLevel: { kind: "green" },
    canDrillDown: true,
    isReparsePoint: false,
    hasMigrationGuide: false,
  };
}

describe("Squarified Treemap layout", () => {
  it("test_squarified_layout_preserves_area_ratio_and_folds_micro_blocks", () => {
    const W = 800;
    const H = 600;
    const items: ViewportBlock[] = [
      makeBlock(1, 500_000),
      makeBlock(2, 300_000),
      makeBlock(3, 198_000),
      // 长尾微小块 (< 0.15%)
      makeBlock(4, 500),
      makeBlock(5, 500),
      makeBlock(6, 500),
      makeBlock(7, 500),
    ];
    const totalBytes = items.reduce((s, b) => s + b.diskSize, 0);
    const rects = computeSquarifiedLayout(items, 0, 0, W, H);

    // 3 个大块 + 1 个聚合块 = 4 块
    expect(rects.length).toBe(4);
    expect(rects.some((r) => r.isAggregated)).toBe(true);

    let areaSum = 0;
    for (const r of rects) {
      expect(r.x).toBeGreaterThanOrEqual(0);
      expect(r.y).toBeGreaterThanOrEqual(0);
      expect(r.x + r.w).toBeLessThanOrEqual(W + 0.01);
      expect(r.y + r.h).toBeLessThanOrEqual(H + 0.01);
      expect(r.w).toBeGreaterThan(0);
      expect(r.h).toBeGreaterThan(0);
      areaSum += r.w * r.h;

      const expectedArea = (r.block.diskSize / totalBytes) * (W * H);
      const ratioDiff = Math.abs(r.w * r.h - expectedArea) / (W * H);
      expect(ratioDiff).toBeLessThan(0.01);
    }

    expect(Math.abs(areaSum - W * H)).toBeLessThan(1);

    // 校验互不重叠
    for (let i = 0; i < rects.length; i++) {
      for (let j = i + 1; j < rects.length; j++) {
        const a = rects[i];
        const b = rects[j];
        const overlapX = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
        const overlapY = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
        expect(overlapX <= 0.01 || overlapY <= 0.01).toBe(true);
      }
    }
  });
});
