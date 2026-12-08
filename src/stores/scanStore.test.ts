import { beforeEach, describe, expect, it } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { useCartStore } from "./cartStore";
import { useScanStore } from "./scanStore";

describe("scanStore", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("test_rescan_clears_stale_cart_items", async () => {
    const scan = useScanStore();
    const cart = useCartStore();
    cart.toggleGreenItem(
      { nodeId: 99, displayName: "旧缓存", fullPath: "C:\\Temp", diskSize: 1024 },
      { kind: "green" }
    );
    expect(cart.items.length).toBe(1);

    await scan.startScan("C:\\");
    expect(cart.items.length).toBe(0);
  });

  it("test_scan_store_disables_actions_during_scanning_and_handles_l2_update", () => {
    const scan = useScanStore();
    scan.appState = "scanning";
    expect(scan.canTriggerScan).toBe(false);
    expect(scan.canTriggerCleanup).toBe(false);
    expect(scan.canCancelScan).toBe(true);

    scan.appState = "browsing";
    scan.focusStack = [0, 5];
    scan.viewport = {
      focusNodeId: 5,
      totalFocusBytes: 50_000_000,
      breadcrumbs: [
        { nodeId: 0, label: "C: 根目录" },
        { nodeId: 5, label: "AppData" },
      ],
      blocks: [
        {
          nodeId: 99,
          name: "SomeApp",
          displayName: "SomeApp",
          vendor: null,
          kind: "directory",
          diskSize: 30_000_000,
          riskLevel: { kind: "unknown" },
          canDrillDown: true,
          isReparsePoint: false,
          hasMigrationGuide: false,
        },
      ],
    };

    scan.handleL2BatchUpdated({
      updatedNodes: [
        {
          nodeId: 99,
          displayName: "[某厂商] 某应用目录",
          vendor: "Acme Corp",
          riskLevel: { kind: "yellow", action: "confirmRecycle" },
        },
      ],
    });

    expect(scan.focusStack).toEqual([0, 5]);
    expect(scan.viewport?.blocks[0].displayName).toBe("[某厂商] 某应用目录");
    expect(scan.viewport?.blocks[0].riskLevel).toEqual({
      kind: "yellow",
      action: "confirmRecycle",
    });
  });
});
