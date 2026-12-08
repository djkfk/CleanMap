import { beforeEach, describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import WikiCard from "./WikiCard.vue";
import { useScanStore } from "../stores/scanStore";
import { useCartStore } from "../stores/cartStore";
import type { NodeWikiDetail, RiskLevel } from "../types/ipc";

function makeDetail(
  nodeId: number,
  riskLevel: RiskLevel,
  overrides: Partial<NodeWikiDetail> = {}
): NodeWikiDetail {
  return {
    nodeId,
    name: "TestDir",
    fullPath: "C:\\TestDir",
    kind: "directory",
    diskSize: 2 * 1024 * 1024 * 1024,
    usedPercent: 4.5,
    fileCount: 120,
    latestMtime: 1700000000,
    isReparsePoint: false,
    canDrillDown: true,
    topExts: [
      { ext: "tmp", permille: 700 },
      { ext: "log", permille: 300 },
    ],
    semantic: {
      displayName: "测试目录",
      vendor: "测试厂商",
      source: "l1Builtin",
      riskLevel,
      whatIsIt: "这是测试目录说明。",
      impactOfDelete: "这是删除后果说明。",
      migrationGuideSlug: riskLevel.kind === "yellow" && riskLevel.action === "guideOnly" ? "wechat" : null,
      isSuspectedResidual: false,
      ruleId: null,
    },
    ...overrides,
  };
}

describe("WikiCard seven-state privilege isolation", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("test_renders_all_seven_risk_states_with_strict_action_isolation", async () => {
    const scan = useScanStore();
    const cart = useCartStore();
    scan.appState = "browsing";

    // 1. Red: 物理锁死，无删除或入车按钮
    scan.selectedNodeDetail = makeDetail(1, { kind: "red" });
    const wrapper = mount(WikiCard);
    expect(wrapper.text()).toContain("系统保护中");
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="btn-yellow-recycle"]').exists()).toBe(false);

    // 2. Yellow::GuideOnly: 内联 3 步搬家图文向导，物理无删除按钮
    scan.selectedNodeDetail = makeDetail(2, { kind: "yellow", action: "guideOnly" });
    await wrapper.vm.$nextTick();
    expect(wrapper.text()).toContain("官方无损搬家");
    expect(wrapper.find("svg").exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="btn-yellow-recycle"]').exists()).toBe(false);

    // 3. Yellow::SystemCleanTool: 唤起系统磁盘清理
    scan.selectedNodeDetail = makeDetail(3, { kind: "yellow", action: "systemCleanTool" });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="btn-system-clean"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);

    // 4. Yellow::ConfirmRecycle: 仅展示二次确认按钮，绝不入车
    scan.selectedNodeDetail = makeDetail(4, { kind: "yellow", action: "confirmRecycle" });
    await wrapper.vm.$nextTick();
    const yellowBtn = wrapper.find('[data-testid="btn-yellow-recycle"]');
    expect(yellowBtn.exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);
    await yellowBtn.trigger("click");
    expect(cart.items.length).toBe(0);
    expect(cart.yellowConfirmNode?.nodeId).toBe(4);
    cart.yellowConfirmNode = null;

    // 5. Green: 正常加入/移出纯绿购物车
    scan.selectedNodeDetail = makeDetail(5, { kind: "green" });
    await wrapper.vm.$nextTick();
    const greenBtn = wrapper.find('[data-testid="btn-add-cart"]');
    expect(greenBtn.exists()).toBe(true);
    await greenBtn.trigger("click");
    expect(cart.items.length).toBe(1);
    expect(cart.items[0].nodeId).toBe(5);
    await greenBtn.trigger("click");
    expect(cart.items.length).toBe(0);

    // 6. RecycleBin: 打开系统回收站查看
    scan.selectedNodeDetail = makeDetail(6, { kind: "recycleBin" });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="btn-open-recycle-bin"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);

    // 7. Unknown: 默认保护 + V1.5 脱敏 AI 预览入口，无删除按钮
    scan.selectedNodeDetail = makeDetail(7, { kind: "unknown" });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="btn-ai-preview"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);
  });
});
