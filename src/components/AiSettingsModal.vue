<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useScanStore } from "../stores/scanStore";
import type { SaveAiConfigInput } from "../types/ipc";

interface ProviderPreset {
  id: string;
  label: string;
  baseUrl: string;
  model: string;
  requiresKey: boolean;
  hint: string;
}

const PROVIDER_PRESETS: ProviderPreset[] = [
  {
    id: "deepseek",
    label: "DeepSeek",
    baseUrl: "https://api.deepseek.com/v1",
    model: "deepseek-chat",
    requiresKey: true,
    hint: "高性价比中文理解，推荐 deepseek-chat",
  },
  {
    id: "qwen",
    label: "通义千问",
    baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    model: "qwen-plus",
    requiresKey: true,
    hint: "阿里云百炼 OpenAI 兼容模式",
  },
  {
    id: "siliconflow",
    label: "硅基流动",
    baseUrl: "https://api.siliconflow.cn/v1",
    model: "Qwen/Qwen2.5-7B-Instruct",
    requiresKey: true,
    hint: "聚合多种免费与高速开源大模型",
  },
  {
    id: "openai",
    label: "OpenAI",
    baseUrl: "https://api.openai.com/v1",
    model: "gpt-4o-mini",
    requiresKey: true,
    hint: "官方 GPT 接口或兼容代理地址",
  },
  {
    id: "ollama",
    label: "Ollama 本地",
    baseUrl: "http://127.0.0.1:11434/v1",
    model: "qwen2.5:7b",
    requiresKey: false,
    hint: "本机零外网隐私运行，无需 API Key",
  },
  {
    id: "custom",
    label: "自定义",
    baseUrl: "",
    model: "",
    requiresKey: false,
    hint: "任意兼容 OpenAI /v1/chat/completions 协议的服务",
  },
];

const scanStore = useScanStore();

const enabled = ref(true);
const providerPreset = ref("deepseek");
const baseUrl = ref("https://api.deepseek.com/v1");
const model = ref("deepseek-chat");
const apiKeyInput = ref("");
const clearStoredKey = ref(false);
const timeoutSecs = ref(25);

const testing = ref(false);
const saving = ref(false);
const testResult = ref<{ ok: boolean; message: string } | null>(null);
const saveError = ref<string | null>(null);

const activePreset = computed(
  () =>
    PROVIDER_PRESETS.find((p) => p.id === providerPreset.value) ??
    PROVIDER_PRESETS[PROVIDER_PRESETS.length - 1]
);

const hasEffectiveStoredKey = computed(
  () => scanStore.aiConfig.hasApiKey && !clearStoredKey.value
);

function syncFromStore() {
  const cfg = scanStore.aiConfig;
  enabled.value = cfg.enabled;
  providerPreset.value = cfg.providerPreset || "deepseek";
  baseUrl.value = cfg.baseUrl || "https://api.deepseek.com/v1";
  model.value = cfg.model || "deepseek-chat";
  timeoutSecs.value = cfg.timeoutSecs || 25;
  apiKeyInput.value = "";
  clearStoredKey.value = false;
  testResult.value = null;
  saveError.value = null;
}

watch(
  () => scanStore.aiSettingsOpen,
  (open) => {
    if (open) {
      syncFromStore();
    }
  },
  { immediate: true }
);

function selectPreset(preset: ProviderPreset) {
  providerPreset.value = preset.id;
  if (preset.id !== "custom") {
    baseUrl.value = preset.baseUrl;
    model.value = preset.model;
  }
  testResult.value = null;
  saveError.value = null;
}

function handleClearStoredKey() {
  clearStoredKey.value = true;
  apiKeyInput.value = "";
  testResult.value = null;
}

function buildPayload(): SaveAiConfigInput {
  let apiKey: string | null = null;
  if (clearStoredKey.value) {
    apiKey = "";
  } else if (apiKeyInput.value.trim().length > 0) {
    apiKey = apiKeyInput.value.trim();
  }
  return {
    enabled: enabled.value,
    providerPreset: providerPreset.value,
    baseUrl: baseUrl.value.trim(),
    model: model.value.trim(),
    apiKey,
    timeoutSecs: Number(timeoutSecs.value) || 25,
  };
}

async function handleTestConnection() {
  saveError.value = null;
  testResult.value = null;
  testing.value = true;
  try {
    const res = await scanStore.testAiConnection(buildPayload());
    testResult.value = {
      ok: true,
      message: `连接成功（${res.latencyMs} ms）· 模型回复：${res.modelEcho}`,
    };
  } catch (err) {
    testResult.value = {
      ok: false,
      message: String(err),
    };
  } finally {
    testing.value = false;
  }
}

async function handleSave() {
  saveError.value = null;
  saving.value = true;
  try {
    await scanStore.saveAiConfig(buildPayload());
    scanStore.aiSettingsOpen = false;
  } catch (err) {
    saveError.value = String(err);
  } finally {
    saving.value = false;
  }
}

function closeModal() {
  if (saving.value || testing.value) return;
  scanStore.aiSettingsOpen = false;
}
</script>

<template>
  <div
    v-if="scanStore.aiSettingsOpen"
    class="fixed inset-0 z-50 bg-slate-900/45 flex items-center justify-center p-4"
  >
    <div
      class="bg-white rounded-2xl shadow-xl max-w-lg w-full p-5 space-y-4 border border-slate-200 max-h-[90vh] overflow-y-auto"
    >
      <!-- 标题栏 -->
      <div class="flex items-center justify-between border-b border-slate-100 pb-3">
        <div>
          <h3 class="text-base font-bold text-slate-900">🤖 AI 智能目录顾问设置</h3>
          <p class="text-[11px] text-slate-500 mt-0.5">
            接入 OpenAI 兼容大模型或本地 Ollama，按需解读未知文件夹用途
          </p>
        </div>
        <button
          type="button"
          @click="closeModal"
          class="text-slate-400 hover:text-slate-700 text-sm px-2 py-1 cursor-pointer"
        >
          ✕
        </button>
      </div>

      <!-- 启用总开关 -->
      <label
        class="flex items-center justify-between rounded-xl border border-slate-200 bg-slate-50 px-3.5 py-2.5 cursor-pointer"
      >
        <div>
          <div class="text-xs font-semibold text-slate-800">启用 AI 目录顾问入口</div>
          <div class="text-[11px] text-slate-500">
            关闭后将隐藏卡片上的 AI 按钮并恢复纯离线浏览（已加密的密钥会保留）
          </div>
        </div>
        <input
          v-model="enabled"
          data-testid="toggle-ai-enabled"
          type="checkbox"
          class="h-4 w-4 accent-emerald-600 cursor-pointer"
        />
      </label>

      <!-- 服务商预设模板 -->
      <div class="space-y-1.5">
        <div class="text-xs font-semibold text-slate-700">选择服务商预设</div>
        <div class="grid grid-cols-3 gap-1.5">
          <button
            v-for="preset in PROVIDER_PRESETS"
            :key="preset.id"
            :data-testid="`preset-${preset.id}`"
            type="button"
            @click="selectPreset(preset)"
            :class="[
              'rounded-lg border px-2.5 py-1.5 text-xs font-medium transition cursor-pointer',
              providerPreset === preset.id
                ? 'border-emerald-500 bg-emerald-50 text-emerald-800'
                : 'border-slate-200 bg-white text-slate-700 hover:bg-slate-50',
            ]"
          >
            {{ preset.label }}
          </button>
        </div>
        <p class="text-[11px] text-slate-500">{{ activePreset.hint }}</p>
      </div>

      <!-- 接口地址 & 模型 & API Key 表单 -->
      <div class="space-y-3 text-xs">
        <div>
          <label class="block font-medium text-slate-700 mb-1">接口地址 (Base URL)</label>
          <input
            v-model="baseUrl"
            data-testid="input-ai-baseurl"
            type="text"
            placeholder="例如 https://api.deepseek.com/v1 或 http://127.0.0.1:11434/v1"
            class="w-full rounded-lg border border-slate-300 px-3 py-2 text-xs font-mono focus:border-emerald-500 focus:outline-none"
          />
        </div>

        <div class="grid grid-cols-3 gap-2.5">
          <div class="col-span-2">
            <label class="block font-medium text-slate-700 mb-1">模型名称 (Model)</label>
            <input
              v-model="model"
              data-testid="input-ai-model"
              type="text"
              placeholder="例如 deepseek-chat / qwen2.5:7b"
              class="w-full rounded-lg border border-slate-300 px-3 py-2 text-xs font-mono focus:border-emerald-500 focus:outline-none"
            />
          </div>
          <div>
            <label class="block font-medium text-slate-700 mb-1">超时 (秒)</label>
            <input
              v-model.number="timeoutSecs"
              type="number"
              min="5"
              max="120"
              class="w-full rounded-lg border border-slate-300 px-3 py-2 text-xs tabular-nums focus:border-emerald-500 focus:outline-none"
            />
          </div>
        </div>

        <div>
          <div class="flex items-center justify-between mb-1">
            <label class="font-medium text-slate-700">
              API Key
              <span v-if="!activePreset.requiresKey" class="text-slate-400 font-normal">
                （当前预设可留空）
              </span>
            </label>
            <button
              v-if="hasEffectiveStoredKey"
              data-testid="btn-clear-api-key"
              type="button"
              @click="handleClearStoredKey"
              class="text-[11px] text-rose-600 hover:underline cursor-pointer"
            >
              清空已存密钥
            </button>
          </div>
          <input
            v-model="apiKeyInput"
            data-testid="input-ai-apikey"
            type="password"
            autocomplete="off"
            :placeholder="
              hasEffectiveStoredKey
                ? `已加密保存 (${scanStore.aiConfig.maskedApiKey})，留空则保持不变`
                : activePreset.requiresKey
                  ? '请输入 API Key（本地 Windows DPAPI 加密存储）'
                  : 'Ollama 等本地服务无需填写'
            "
            @input="clearStoredKey = false"
            class="w-full rounded-lg border border-slate-300 px-3 py-2 text-xs font-mono focus:border-emerald-500 focus:outline-none"
          />
          <p v-if="clearStoredKey" class="text-[11px] text-amber-700 mt-1">
            已标记清空旧密钥，点击下方“保存配置”后生效。
          </p>
        </div>
      </div>

      <!-- 测试结果 / 错误反馈 -->
      <div
        v-if="testResult"
        :class="[
          'rounded-lg border px-3 py-2 text-xs',
          testResult.ok
            ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
            : 'border-rose-200 bg-rose-50 text-rose-800',
        ]"
      >
        {{ testResult.ok ? "✅" : "❌" }} {{ testResult.message }}
      </div>
      <div
        v-if="saveError"
        class="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-800"
      >
        ❌ {{ saveError }}
      </div>

      <!-- 隐私承诺说明 -->
      <div class="rounded-lg bg-slate-50 border border-slate-200 px-3 py-2 text-[11px] text-slate-600 leading-relaxed">
        🔒 <strong>隐私与安全保障</strong>：API Key 经 Windows DPAPI 绑定当前系统账户加密落盘；AI 仅在您手动点击分析时发送脱敏目录结构（已抹除系统用户名，绝不读取文件内容），且 AI 结果绝不自动加入批量清理购物车。
      </div>

      <!-- 底部操作区 -->
      <div class="flex items-center justify-between gap-2 pt-1">
        <button
          data-testid="btn-ai-test"
          type="button"
          :disabled="testing || saving"
          @click="handleTestConnection"
          class="rounded-lg border border-slate-300 bg-white px-3.5 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50 cursor-pointer"
        >
          {{ testing ? "⏳ 正在测试连接..." : "🔌 测试连接" }}
        </button>
        <div class="flex gap-2">
          <button
            type="button"
            :disabled="saving || testing"
            @click="closeModal"
            class="rounded-lg border border-slate-300 px-3.5 py-2 text-xs text-slate-700 hover:bg-slate-50 cursor-pointer"
          >
            取消
          </button>
          <button
            data-testid="btn-ai-save"
            type="button"
            :disabled="saving || testing"
            @click="handleSave"
            class="rounded-lg bg-emerald-600 px-4 py-2 text-xs font-semibold text-white hover:bg-emerald-700 disabled:opacity-50 cursor-pointer"
          >
            {{ saving ? "保存中..." : "💾 保存配置" }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
