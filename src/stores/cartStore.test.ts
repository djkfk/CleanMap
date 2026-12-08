import { beforeEach, describe, expect, it } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { useCartStore } from "./cartStore";

describe("cartStore", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("test_cart_store_rejects_non_green_items", () => {
    const cart = useCartStore();

    cart.toggleGreenItem(
      { nodeId: 10, displayName: "系统核心", fullPath: "C:\\Windows", diskSize: 1024 },
      { kind: "red" }
    );
    cart.toggleGreenItem(
      { nodeId: 11, displayName: "微信记录", fullPath: "C:\\WeChat", diskSize: 2048 },
      { kind: "yellow", action: "guideOnly" }
    );
    cart.toggleGreenItem(
      { nodeId: 12, displayName: "个人大文件", fullPath: "C:\\Downloads\\a.iso", diskSize: 4096 },
      { kind: "yellow", action: "confirmRecycle" }
    );
    cart.toggleGreenItem(
      { nodeId: 13, displayName: "未知目录", fullPath: "C:\\Unknown", diskSize: 512 },
      { kind: "unknown" }
    );

    expect(cart.items.length).toBe(0);

    cart.toggleGreenItem(
      { nodeId: 14, displayName: "临时缓存", fullPath: "C:\\Windows\\Temp", diskSize: 8192 },
      { kind: "green" }
    );
    expect(cart.items.length).toBe(1);
    expect(cart.totalBytes).toBe(8192);
  });
});
