import type { RiskLevel, ViewportBlock } from "../../types/ipc";
import { computeSquarifiedLayout, formatBytes, type TreemapRect } from "./layout";

interface PaletteColor {
  bg: string;
  bgHover: string;
  border: string;
  dot: string;
  title: string;
  sub: string;
}

function getRiskPalette(risk: RiskLevel, isAggregated: boolean): PaletteColor {
  if (isAggregated || risk.kind === "unknown") {
    return {
      bg: "#f1f5f9",
      bgHover: "#e2e8f0",
      border: "#94a3b8",
      dot: "#64748b",
      title: "#1e293b",
      sub: "#475569",
    };
  }
  switch (risk.kind) {
    case "green":
      return {
        bg: "#ecfdf5",
        bgHover: "#d1fae5",
        border: "#10b981",
        dot: "#059669",
        title: "#064e3b",
        sub: "#047857",
      };
    case "yellow":
      return {
        bg: "#fffbeb",
        bgHover: "#fef3c7",
        border: "#f59e0b",
        dot: "#d97706",
        title: "#78350f",
        sub: "#92400e",
      };
    case "red":
      return {
        bg: "#fef2f2",
        bgHover: "#fee2e2",
        border: "#ef4444",
        dot: "#dc2626",
        title: "#7f1d1d",
        sub: "#991b1b",
      };
    case "recycleBin":
      return {
        bg: "#eff6ff",
        bgHover: "#dbeafe",
        border: "#3b82f6",
        dot: "#2563eb",
        title: "#1e3a8a",
        sub: "#1d4ed8",
      };
  }
}

function easeOutCubic(t: number): number {
  return 1 - Math.pow(1 - t, 3);
}

function drawRoundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  const rad = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rad, y);
  ctx.lineTo(x + w - rad, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + rad);
  ctx.lineTo(x + w, y + h - rad);
  ctx.quadraticCurveTo(x + w, y + h, x + w - rad, y + h);
  ctx.lineTo(x + rad, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - rad);
  ctx.lineTo(x, y + rad);
  ctx.quadraticCurveTo(x, y, x + rad, y);
  ctx.closePath();
}

function truncateText(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number
): string {
  if (maxWidth <= 8) return "";
  if (ctx.measureText(text).width <= maxWidth) return text;
  let lo = 0;
  let hi = text.length;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (ctx.measureText(text.slice(0, mid) + "…").width <= maxWidth) {
      lo = mid;
    } else {
      hi = mid - 1;
    }
  }
  return lo > 0 ? text.slice(0, lo) + "…" : "";
}

export interface RenderOptions {
  selectedNodeId: number | null;
  hoveredNodeId: number | null;
  cartNodeIds: Set<number>;
}

export class TreemapCanvasRenderer {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D;
  private width = 0;
  private height = 0;
  private dpr = 1;
  private targetRects: TreemapRect[] = [];
  private prevRectMap = new Map<number, { x: number; y: number; w: number; h: number }>();
  private currentRects: TreemapRect[] = [];
  private animStart = 0;
  private animDurationMs = 220;
  private animFrameId: number | null = null;
  private lastOptions: RenderOptions = {
    selectedNodeId: null,
    hoveredNodeId: null,
    cartNodeIds: new Set(),
  };

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      throw new Error("Canvas 2D context unavailable");
    }
    this.ctx = ctx;
  }

  public resize(cssWidth: number, cssHeight: number) {
    this.width = Math.max(1, cssWidth);
    this.height = Math.max(1, cssHeight);
    this.dpr = window.devicePixelRatio || 1;
    this.canvas.width = Math.round(this.width * this.dpr);
    this.canvas.height = Math.round(this.height * this.dpr);
    this.canvas.style.width = `${this.width}px`;
    this.canvas.style.height = `${this.height}px`;
  }

  public setBlocks(blocks: ViewportBlock[], options: RenderOptions, animate = true) {
    this.lastOptions = options;
    this.prevRectMap.clear();
    for (const r of this.currentRects) {
      this.prevRectMap.set(r.block.nodeId, { x: r.x, y: r.y, w: r.w, h: r.h });
    }
    this.targetRects = computeSquarifiedLayout(blocks, 4, 4, Math.max(1, this.width - 8), Math.max(1, this.height - 8));

    if (!animate || this.prevRectMap.size === 0) {
      this.currentRects = this.targetRects;
      this.drawFrame(1);
      return;
    }

    if (this.animFrameId !== null) {
      cancelAnimationFrame(this.animFrameId);
    }
    this.animStart = performance.now();
    const tick = (now: number) => {
      const elapsed = now - this.animStart;
      const rawT = Math.min(1, elapsed / this.animDurationMs);
      const t = easeOutCubic(rawT);
      this.drawFrame(t);
      if (rawT < 1) {
        this.animFrameId = requestAnimationFrame(tick);
      } else {
        this.currentRects = this.targetRects;
        this.animFrameId = null;
      }
    };
    this.animFrameId = requestAnimationFrame(tick);
  }

  public updateOptions(options: RenderOptions) {
    this.lastOptions = options;
    if (this.animFrameId === null) {
      this.drawFrame(1);
    }
  }

  public hitTest(x: number, y: number): TreemapRect | null {
    for (const r of this.targetRects) {
      if (x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h) {
        return r;
      }
    }
    return null;
  }

  public destroy() {
    if (this.animFrameId !== null) {
      cancelAnimationFrame(this.animFrameId);
      this.animFrameId = null;
    }
  }

  private drawFrame(t: number) {
    const ctx = this.ctx;
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, this.width, this.height);

    const interpolated: TreemapRect[] = [];
    for (const target of this.targetRects) {
      const prev = this.prevRectMap.get(target.block.nodeId);
      let x = target.x;
      let y = target.y;
      let w = target.w;
      let h = target.h;
      if (prev && t < 1) {
        x = prev.x + (target.x - prev.x) * t;
        y = prev.y + (target.y - prev.y) * t;
        w = prev.w + (target.w - prev.w) * t;
        h = prev.h + (target.h - prev.h) * t;
      }
      const rect: TreemapRect = { ...target, x, y, w, h };
      interpolated.push(rect);
      this.drawBlock(rect);
    }
    this.currentRects = interpolated;
  }

  private drawBlock(rect: TreemapRect) {
    const gap = 2;
    const x = rect.x + gap;
    const y = rect.y + gap;
    const w = rect.w - gap * 2;
    const h = rect.h - gap * 2;
    if (w <= 1 || h <= 1) return;

    const { block, isAggregated } = rect;
    const palette = getRiskPalette(block.riskLevel, isAggregated);
    const isSelected = this.lastOptions.selectedNodeId === block.nodeId;
    const isHovered = this.lastOptions.hoveredNodeId === block.nodeId;
    const isInCart = this.lastOptions.cartNodeIds.has(block.nodeId);

    const ctx = this.ctx;
    drawRoundedRectPath(ctx, x, y, w, h, Math.min(6, w / 4, h / 4));
    ctx.fillStyle = isHovered ? palette.bgHover : palette.bg;
    ctx.fill();

    ctx.lineWidth = isSelected ? 2.5 : 1;
    ctx.strokeStyle = isSelected ? "#0f172a" : palette.border;
    ctx.stroke();

    const padX = 8;
    const padY = 8;
    const innerW = w - padX * 2;
    if (innerW <= 12) return;

    // 三档自适应排版降级:
    // 大色块: w >= 140 && h >= 78
    // 中色块: w >= 80 && h >= 46
    // 小色块: w >= 36 && h >= 24
    if (w >= 140 && h >= 78) {
      // 右上角状态角标
      let badgeText = "";
      if (isInCart) {
        badgeText = "✓ 已选";
      } else if (block.riskLevel.kind === "red") {
        badgeText = "🔒";
      } else if (block.hasMigrationGuide) {
        badgeText = "官方搬家";
      } else if (block.canDrillDown) {
        badgeText = "↘";
      }

      let badgeWidth = 0;
      if (badgeText) {
        ctx.font = '600 12px "Microsoft YaHei UI", system-ui, sans-serif';
        badgeWidth = ctx.measureText(badgeText).width + 8;
        ctx.fillStyle = isInCart ? "#059669" : palette.sub;
        ctx.textAlign = "right";
        ctx.textBaseline = "top";
        ctx.fillText(badgeText, x + w - padX, y + padY);
      }

      // 第一行: 状态圆点 + 中文名
      ctx.beginPath();
      ctx.arc(x + padX + 4, y + padY + 8, 4, 0, Math.PI * 2);
      ctx.fillStyle = palette.dot;
      ctx.fill();

      ctx.font = '600 13px "Microsoft YaHei UI", system-ui, sans-serif';
      ctx.fillStyle = palette.title;
      ctx.textAlign = "left";
      ctx.textBaseline = "top";
      const titleText = truncateText(ctx, block.displayName, innerW - 14 - badgeWidth);
      ctx.fillText(titleText, x + padX + 12, y + padY);

      // 第二行: 加粗占用容量
      ctx.font = '700 15px "Microsoft YaHei UI", system-ui, sans-serif';
      ctx.fillStyle = palette.title;
      ctx.fillText(formatBytes(block.diskSize), x + padX, y + padY + 23);

      // 第三行: 浅色原始文件夹名
      ctx.font = '400 12px "Microsoft YaHei UI", system-ui, sans-serif';
      ctx.fillStyle = palette.sub;
      const rawLine = truncateText(ctx, block.name, innerW);
      if (rawLine) {
        ctx.fillText(rawLine, x + padX, y + padY + 46);
      }
    } else if (w >= 80 && h >= 46) {
      ctx.beginPath();
      ctx.arc(x + padX + 3, y + padY + 7, 3.5, 0, Math.PI * 2);
      ctx.fillStyle = palette.dot;
      ctx.fill();

      ctx.font = '600 12px "Microsoft YaHei UI", system-ui, sans-serif';
      ctx.fillStyle = palette.title;
      ctx.textAlign = "left";
      ctx.textBaseline = "top";
      const prefix = isInCart ? "✓ " : "";
      const titleText = truncateText(ctx, `${prefix}${block.displayName}`, innerW - 11);
      ctx.fillText(titleText, x + padX + 10, y + padY);

      ctx.font = '700 12px "Microsoft YaHei UI", system-ui, sans-serif';
      ctx.fillStyle = palette.sub;
      ctx.fillText(formatBytes(block.diskSize), x + padX, y + padY + 20);
    } else if (w >= 36 && h >= 24) {
      ctx.font = '600 12px "Microsoft YaHei UI", system-ui, sans-serif';
      ctx.fillStyle = palette.title;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      const sizeStr = truncateText(ctx, formatBytes(block.diskSize), w - 6);
      if (sizeStr) {
        ctx.fillText(sizeStr, x + w / 2, y + h / 2);
      }
    }
  }
}
