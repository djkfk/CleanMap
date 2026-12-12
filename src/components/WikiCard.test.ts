import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import WikiCard from "./WikiCard.vue";
import { useScanStore } from "../stores/scanStore";
import { useCartStore } from "../stores/cartStore";
import { tauriApi } from "../api/tauri";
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
      source: riskLevel.kind === "unknown" ? "unclassified" : "l1Builtin",
      riskLevel,
      whatIsIt: "这是测试目录说明。",
      impactOfDelete: "这是删除后果说明。",
      migrationGuideSlug:
        riskLevel.kind === "yellow" && riskLevel.action === "guideOnly" ? "wechat" : null,
      isSuspectedResidual: false,
      ruleId: null,
      aiAdviceLevel: null,
    },
    ...overrides,
  };
}

describe("WikiCard seven-state privilege isolation", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    vi.restoreAllMocks();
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

    // 7. Unknown: 默认保护 + L3 AI 分析入口，无删除按钮
    scan.selectedNodeDetail = makeDetail(7, { kind: "unknown" });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="btn-ai-analyze"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);
  });

  it("test_l3_ai_advisor_controls_visibility_privacy_and_isolation", async () => {
    const scan = useScanStore();
    scan.appState = "browsing";
    scan.aiConfig.enabled = true;
    scan.aiConfig.isConfigured = false;

    const featureSpy = vi.spyOn(tauriApi, "getNodeSanitizedFeatures").mockResolvedValue({
      maskedRelPath: "%LOCALAPPDATA%/Acme/MysteryCache",
      totalSizeBytes: 1024 * 1024 * 128,
      fileCount: 42,
      childDirNames: ["shaders", "tmp"],
      topExtensions: [["bin", 85.0]],
      peCompany: null,
      peProduct: null,
      daysSinceModified: 15,
    });

    // 1. Unknown 未配置 AI 时点击分析应自动弹出 AI 设置弹窗
    scan.selectedNodeDetail = makeDetail(10, { kind: "unknown" });
    const wrapper = mount(WikiCard);
    await wrapper.find('[data-testid="btn-ai-analyze"]').trigger("click");
    expect(scan.aiSettingsOpen).toBe(true);
    scan.aiSettingsOpen = false;

    // 2. 展开脱敏特征预览，调用后端真实脱敏特征并渲染
    await wrapper.find('[data-testid="btn-ai-features-toggle"]').trigger("click");
    await flushPromises();
    expect(featureSpy).toHaveBeenCalledWith(10);
    expect(wrapper.text()).toContain("%LOCALAPPDATA%/Acme/MysteryCache");

    // 3. L2 目录同样开放 AI 深度解读；L1 / VirtualUnaccounted 不展示
    scan.selectedNodeDetail = makeDetail(11, { kind: "yellow", action: "confirmRecycle" }, {
      semantic: {
        ...makeDetail(11, { kind: "yellow", action: "confirmRecycle" }).semantic,
        source: "l2PeSignature",
      },
    });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="btn-ai-analyze"]').exists()).toBe(true);

    scan.selectedNodeDetail = makeDetail(12, { kind: "unknown" }, {
      kind: "virtualUnaccounted",
      semantic: {
        ...makeDetail(12, { kind: "unknown" }).semantic,
        source: "systemVirtual",
      },
    });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="btn-ai-analyze"]').exists()).toBe(false);

    // 4. AI 分析为 safeCache 钳制为 Yellow::ConfirmRecycle：展示 L3 徽章、重新分析、二次确认回收，绝无入车按钮
    scan.selectedNodeDetail = makeDetail(13, { kind: "yellow", action: "confirmRecycle" }, {
      semantic: {
        ...makeDetail(13, { kind: "yellow", action: "confirmRecycle" }).semantic,
        displayName: "着色器临时缓存",
        source: "l3Ai",
        aiAdviceLevel: "safeCache",
      },
    });
    await wrapper.vm.$nextTick();
    expect(wrapper.text()).toContain("🤖 L3 AI 智能顾问");
    expect(wrapper.find('[data-testid="btn-ai-reanalyze"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-yellow-recycle"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="btn-add-cart"]').exists()).toBe(false);

    // 5. enabled = false 时隐藏 AI 按钮
    scan.aiConfig.enabled = false;
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="btn-ai-reanalyze"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="btn-ai-analyze"]').exists()).toBe(false);
  });

  it("test_sanitized_features_ignores_stale_response_after_node_switch", async () => {
    const scan = useScanStore();
    scan.appState = "browsing";
    scan.aiConfig.enabled = true;

    let resolveNodeA!: (val: {
      maskedRelPath: string;
      totalSizeBytes: number;
      fileCount: number;
      childDirNames: string[];
      topExtensions: Array<[string, number]>;
      peCompany: string | null;
      peProduct: string | null;
      daysSinceModified: number;
    }) => void;

    const spy = vi.spyOn(tauriApi, "getNodeSanitizedFeatures").mockImplementation((id) => {
      if (id === 21) {
        return new Promise((res) => {
          resolveNodeA = res;
        });
      }
      return Promise.resolve({
        maskedRelPath: "%LOCALAPPDATA%/NodeB",
        totalSizeBytes: 2048,
        fileCount: 2,
        childDirNames: [],
        topExtensions: [],
        peCompany: null,
        peProduct: null,
        daysSinceModified: 1,
      });
    });

    // 在节点 21 点击展开（挂起未返回）
    scan.selectedNodeDetail = makeDetail(21, { kind: "unknown" });
    const wrapper = mount(WikiCard);
    await wrapper.find('[data-testid="btn-ai-features-toggle"]').trigger("click");

    // 快速切换到节点 22，再让节点 21 的旧请求返回
    scan.selectedNodeDetail = makeDetail(22, { kind: "unknown" });
    await wrapper.vm.$nextTick();
    resolveNodeA({
      maskedRelPath: "%LOCALAPPDATA%/StaleNodeA",
      totalSizeBytes: 1024,
      fileCount: 1,
      childDirNames: [],
      topExtensions: [],
      peCompany: null,
      peProduct: null,
      daysSinceModified: 5,
    });
    await flushPromises();

    // 在节点 22 展开特征：绝不能显示 StaleNodeA，必须请求节点 22 并显示 NodeB
    await wrapper.find('[data-testid="btn-ai-features-toggle"]').trigger("click");
    await flushPromises();
    expect(spy).toHaveBeenCalledWith(22);
    expect(wrapper.text()).toContain("%LOCALAPPDATA%/NodeB");
    expect(wrapper.text()).not.toContain("StaleNodeA");
  });
});
