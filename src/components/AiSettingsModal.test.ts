import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import AiSettingsModal from "./AiSettingsModal.vue";
import { useScanStore } from "../stores/scanStore";
import { tauriApi } from "../api/tauri";

describe("AiSettingsModal", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    vi.restoreAllMocks();
  });

  it("test_preset_switch_and_preserve_or_clear_api_key_and_test_connection", async () => {
    const scan = useScanStore();
    scan.aiConfig = {
      enabled: true,
      isConfigured: true,
      providerPreset: "deepseek",
      baseUrl: "https://api.deepseek.com/v1",
      model: "deepseek-chat",
      hasApiKey: true,
      maskedApiKey: "sk-****9999",
      timeoutSecs: 25,
    };
    scan.aiSettingsOpen = true;

    const saveSpy = vi.spyOn(tauriApi, "saveAiConfig").mockImplementation(async (input) => ({
      enabled: input.enabled,
      isConfigured: true,
      providerPreset: input.providerPreset,
      baseUrl: input.baseUrl,
      model: input.model,
      hasApiKey: input.apiKey === "" ? false : true,
      maskedApiKey: input.apiKey === "" ? "" : "sk-****9999",
      timeoutSecs: input.timeoutSecs ?? 25,
    }));

    const testSpy = vi.spyOn(tauriApi, "testAiConnection").mockResolvedValue({
      latencyMs: 320,
      modelEcho: "OK",
    });

    const wrapper = mount(AiSettingsModal);

    // 1. 不改动密码框直接保存，apiKey 应为 null（保留原加密 Key）
    await wrapper.find('[data-testid="btn-ai-save"]').trigger("click");
    await flushPromises();
    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(saveSpy.mock.calls[0][0].apiKey).toBeNull();
    expect(scan.aiSettingsOpen).toBe(false);

    // 2. 重新打开弹窗验证清空密钥
    scan.aiSettingsOpen = true;
    await wrapper.vm.$nextTick();

    await wrapper.find('[data-testid="btn-clear-api-key"]').trigger("click");
    await wrapper.find('[data-testid="btn-ai-save"]').trigger("click");
    await flushPromises();
    expect(saveSpy).toHaveBeenCalledTimes(2);
    expect(saveSpy.mock.calls[1][0].apiKey).toBe("");
    expect(scan.aiSettingsOpen).toBe(false);

    // 3. 重新打开并切换到 Ollama 预设 + 测试连接
    scan.aiSettingsOpen = true;
    await wrapper.vm.$nextTick();
    await wrapper.find('[data-testid="preset-ollama"]').trigger("click");
    const baseInput = wrapper.find('[data-testid="input-ai-baseurl"]').element as HTMLInputElement;
    const modelInput = wrapper.find('[data-testid="input-ai-model"]').element as HTMLInputElement;
    expect(baseInput.value).toBe("http://127.0.0.1:11434/v1");
    expect(modelInput.value).toBe("qwen2.5:7b");

    await wrapper.find('[data-testid="btn-ai-test"]').trigger("click");
    await flushPromises();
    expect(testSpy).toHaveBeenCalledTimes(1);
    expect(wrapper.text()).toContain("320 ms");
  });
});
