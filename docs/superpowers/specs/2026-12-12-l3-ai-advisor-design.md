# 明白清 ClearMap —— L3 AI 智能目录顾问模块技术设计方案

> **日期**：2026-12-12  
> **状态**：待审核（Draft for Review）  
> **关联工程基线**：`docs/智能磁盘空间分析与清理工具_PRD.md`、`docs/智能磁盘空间分析与清理工具_技术架构设计文档.md`、`src-tauri/src/classifier/l3_advisor.rs`

---

## 一、 设计意图与背景（Intent & Why）

在 V1.0 纯离线版本中，L1 内置规则库与 L2 本地注册表/PE 签名探针已能覆盖约 85%+ 的常见系统与国产软件目录；但普通 Windows 用户的 C 盘（尤其是 `AppData`、`ProgramData` 与用户主目录）仍不可避免地存在大量命名晦涩的冷门软件目录、开发工具缓存或历史卸载残留。

面对这些 `⚪ 未知目录`（以及 L2 仅提取出陌生英文厂商名、缺乏具体用途说明的目录），非技术用户依然不敢轻易处置。**L3 AI 智能目录顾问模块**的目标是在严格守住“零文件内容上传、用户名脱敏、物理防误删”三大底线的前提下，允许用户接入自配的 OpenAI 兼容大模型（云端 API 或本地 Ollama），一键按需把陌生文件夹“翻译”为通俗中文的用途解读与处置建议，补齐从“未知”到“看懂并安全决策”的最后一公里。

---

## 二、 目标、非目标与安全红线（Goals / Non-Goals / Anti-Goals）

### 2.1 核心目标（Goals）
1. **通用 OpenAI 兼容接入（BYOK + 本地模型）**：内置 DeepSeek、阿里云通义千问、硅基流动、OpenAI、本地 Ollama 一键预设模板及自定义接口支持，支持一键连通性测试；未配置时保持 V1.0 纯离线零打扰体验。
2. **严格的本地脱敏隐私边界**：仅在用户对单个目录**主动点击触发**时发送请求；输入严格限制为 Rust 后端构造的 `SanitizedDirFeatures`（脱敏相对路径、最多 15 个子目录名、Top 3 扩展名占比、体积与文件数汇总、PE 厂商/产品签名、未修改天数），界面支持一键展开查看实际发送的脱敏 JSON。
3. **API Key 系统级加密存储**：使用 Windows 原生 DPAPI（`CryptProtectData` / `CryptUnprotectData`）绑定当前系统登录用户加密保存 API Key，磁盘不落明文，前端仅回显掩码（如 `sk-****9f2a`）。
4. **本地结果缓存免重复耗费 Token**：按规范化脱敏路径将 AI 分析结果持久化缓存至 `%LOCALAPPDATA%\ClearMap\ai_cache.json`，重复查看或重新扫描后自动命中回填，同时支持手动点击“重新分析”强制刷新。
5. **安装包零膨胀与无跨域阻碍**：复用工程现有 `windows` crate 原生 `WinHttp` 与 `Cryptography` API，**零新增第三方 Cargo 依赖**，单文件体积继续稳控在 `≤ 10 MB`（实测 `~5 MB`），且彻底规避 WebView2 浏览器 CORS 跨域限制。

### 2.2 非目标（Non-Goals）
- **不做全盘后台自动批量 AI 扫描**：扫描完成后不自动向大模型批量外发未知目录列表，避免产生意外 Token 账单、接口限流及隐私疑虑（仅自动回填本地已有 `ai_cache.json` 命中项）。
- **不自建云端中转服务端**：所有请求由用户本机直连其所配置的模型服务商或本地 Ollama 实例。
- **不做多轮自由聊天对话框**：聚焦结构化卡片解读（中文名称、推测归属、用途说明、删除影响、风险评估），保持 KISS 极简交互，不引入聊天机器人复杂状态。

### 2.3 一票否决安全红线（Anti-Goals）
1. **严禁读取或上传任何用户个人文件内容**，严禁上传包含真实 Windows 系统用户名的原始路径，严禁上传具体个人文档文件名（仅提取子目录名与扩展名统计分布）。
2. **防大模型幻觉误删红线（纯绿购物车隔离）**：**无论大模型返回何种“可安全清理”结论，严禁将节点升级为 `🟢 RiskLevel::Green`**，从而物理隔绝 AI 定级目录进入顶部“一键全选安全缓存”与底部批量清理购物车。AI 判定为缓存/残留的真实目录，操作权限**最高仅封顶至 `🟡 ConfirmRecycle`（右侧卡片独立二次确认移入系统回收站）**。
3. **底层禁区一票否决**：凡命中 `cleaner::guard::assert_not_hardcoded_forbidden` 硬编码禁区、重解析点（`is_reparse_point`）或本身为 `Red` / `RecycleBin` / `VirtualUnaccounted` 的节点，AI 分析结果绝不可解锁任何回收操作按钮。

---

## 三、 全局约束（Constraints）

- **运行平台**：Windows 10 / Windows 11 (x64)。
- **技术栈约束**：后端保持同步核心 + Tauri 内置异步命令包装（`tauri::async_runtime::spawn_blocking` 执行阻塞型 WinHTTP 请求），不向 `Cargo.toml` 添加 `reqwest` / `openssl` / `rustls` 等重型网络依赖；在现有 `windows = "0.58"` 中按需开启 `"Win32_Networking_WinHttp"` 与 `"Win32_Security_Cryptography"` 两个官方特性。
- **本地数据收敛**：所有新增持久化文件统一存放于 `%LOCALAPPDATA%\ClearMap\`（`ai_config.json` 与 `ai_cache.json`）。
- **并发与锁安全**：网络请求（耗时通常 2～25 秒）执行期间**严禁持有 `AppState.tree` 读写锁**，保证用户在 AI 分析等待期间仍可正常浏览树图或切换节点。

---

## 四、 备选方案权衡与选型结论（Approaches）

| 方案 | 核心做法 | 优势 | 劣势与妥协 | 结论 |
| :--- | :--- | :--- | :--- | :---: |
| **方案 1：Rust 原生全闭环（WinHTTP + DPAPI + 本地缓存）** | 启用现有 `windows` crate 的 `WinHttp` 与 `Cryptography`，由后端统一完成脱敏特征提取、DPAPI 密钥加解密、OpenAI 兼容 HTTP/HTTPS 调用与本地缓存。 | **零新增第三方依赖**，安装包零膨胀；自动复用系统 TLS 证书库与系统代理；**无浏览器 CORS 跨域拦截**（公网 API 与本地 `127.0.0.1:11434` Ollama 均直通）；物理锁死脱敏边界与密钥安全。 | 需在 Rust 层编写约 120～160 行 WinHTTP 与 DPAPI 安全封装代码。 | **✅ 已选定** |
| **方案 2：Rust 后端引入 `reqwest` 第三方库** | 同样在后端闭环脱敏与缓存，但引入 `reqwest` + TLS 依赖发请求。 | HTTP 调用代码更简短。 | 引入完整第三方 HTTP/TLS 依赖树，二进制膨胀 `1.5～2.5 MB`，企业自签证书/系统代理兼容性不如系统原生栈。 | 淘汰 |
| **方案 3：Rust 仅导出脱敏特征，前端 WebView2 `fetch` 直调** | 后端提供脱敏特征查询命令，前端直接 `fetch` 调大模型，配置存 `localStorage`。 | 前端开发最快。 | 本地 Ollama 及部分中转网关在 `tauri.localhost` 源下易触发 **CORS 跨域失败**；API Key 明文存于前端安全性弱。 | 淘汰 |

---

## 五、 核心详细设计（Detailed Design）

### 5.1 工程文件结构与职责划分

遵循单文件单一职责原则，新增与改动边界如下：

- **Rust 后端 (`src-tauri/`)**
  - `Cargo.toml`：在 `[dependencies.windows]` 的 `features` 中新增 `"Win32_Networking_WinHttp"` 与 `"Win32_Security_Cryptography"`。
  - `src/classifier/ai_storage.rs`（新增）：负责 DPAPI 加解密、`%LOCALAPPDATA%\ClearMap\ai_config.json` 配置读写与掩码生成、`ai_cache.json`（上限 500 条按时间戳淘汰）读写。
  - `src/classifier/winhttp_client.rs`（新增）：封装安全的 WinHTTP 同步 `POST` JSON 客户端（URL 解析、HTTP/HTTPS 自动切换、系统代理继承、超时控制、状态码与错误可读化）。
  - `src/classifier/l3_advisor.rs`（扩展）：完善 `SanitizedDirFeatures`、实现 `OpenAiCompatibleAdvisor`（Base URL 智能归一化、System/User Prompt 组装、鲁棒 JSON 提取与反序列化、含子树递归保护的防幻觉风险钳制映射）。
  - `src/store/viewport.rs`（微调）：调整 `is_transparent_container_name` 穿透判定，确保含 L1 子节点或已知系统/厂商中间层（如 `AppData`/`Local`/`Microsoft`）的父容器即使被 `L3Ai` 解读过也继续自动穿透，绝不吞没内部已识别的 L1 绿块与红块。
  - `src/models.rs`：扩展 `SemanticSource::L3Ai`、`SemanticInfo.ai_advice_level` 及 AI 设置 DTO。
  - `src/commands.rs` & `src/lib.rs`：在 `AppState` 挂载 AI 配置/缓存锁，新增 5 个 IPC 命令并在扫描完成 / 查询详情时接入本地 `ai_cache` 零联网回填。
- **Vue 3 前端 (`src/`)**
  - `src/types/ipc.ts` & `src/api/tauri.ts`：同步新增类型与 4 个 IPC 调用封装。
  - `src/components/AiSettingsModal.vue`（新增）：AI 大模型配置弹窗（6 种服务商预设切换、Base URL / API Key / Model 表单、测试连接状态反馈、保存与清空）。
  - `src/components/TopHeader.vue`：顶部操作区新增 `🤖 AI 设置` 按钮（展示已就绪小圆点状态）。
  - `src/components/WikiCard.vue`：升级未知目录与 L2 目录的 AI 顾问交互区（一键触发分析、未配置自动拉起设置弹窗、加载动画、AI 风险评估标签、可折叠查看后端真实脱敏特征 JSON、支持点击“重新分析”）。
  - `src/stores/scanStore.ts`：维护 `aiConfigured` / `aiSettingsOpen` 状态，以及单节点 AI 分析完成后的 `selectedNodeDetail` 与 `viewport.blocks` 同步刷新。

---

### 5.2 数据模型与 IPC 契约设计

#### 1. 预设服务商模板（前端内置常量，后端按通用协议处理）

| `providerPreset` | 显示名称 | 默认 `baseUrl` | 默认 `model` | 是否要求 API Key |
| :--- | :--- | :--- | :--- | :---: |
| `"deepseek"` | DeepSeek 官方 | `https://api.deepseek.com/v1` | `deepseek-chat` | 是 |
| `"qwen"` | 阿里云百炼 (通义千问) | `https://dashscope.aliyuncs.com/compatible-mode/v1` | `qwen-plus` | 是 |
| `"siliconflow"` | 硅基流动 SiliconFlow | `https://api.siliconflow.cn/v1` | `Qwen/Qwen2.5-7B-Instruct` | 是 |
| `"openai"` | OpenAI 官方 | `https://api.openai.com/v1` | `gpt-4o-mini` | 是 |
| `"ollama"` | Ollama 本地模型 | `http://127.0.0.1:11434/v1` | `qwen2.5:7b` | 否（免 Key） |
| `"custom"` | 自定义 OpenAI 兼容接口 | 用户自定义 | 用户自定义 | 可选 |

#### 2. 配置存储与前后端 DTO（驼峰 JSON 契约）

- **磁盘落盘结构 (`ai_config.json`)**：
  ```rust
  pub struct StoredAiConfig {
      pub enabled: bool,                         // 默认为 true；允许用户临时关闭 AI 入口但保留已加密保存的 Key
      pub provider_preset: String,
      pub base_url: String,
      pub model: String,
      pub encrypted_api_key_hex: Option<String>, // DPAPI CryptProtectData 密文十六进制编码
      pub timeout_secs: u32,                     // 默认 25，范围 5..=120
  }
  ```
  > **`enabled` 默认值与行为边界（工程约定）**：首次启动无配置文件时默认 `enabled = true, is_configured = false`，此时卡片展示 AI 分析按钮并在点击时引导弹出设置框；仅当用户在 `AiSettingsModal` 中主动将“启用 AI 目录顾问”开关置为 `false` 时，前端隐藏卡片 AI 入口、后端跳过 `ai_cache.json` 自动回填并拒绝 `analyze_node_with_ai` 调用，同时完整保留磁盘中已加密的 API Key 供随时重新开启。
- **前端读取视图 (`AiConfigView`)**：
  ```rust
  pub struct AiConfigView {
      pub enabled: bool,
      pub is_configured: bool,     // base_url 与 model 非空，且（provider == "ollama" | "custom" 或 has_api_key 为 true）
      pub provider_preset: String,
      pub base_url: String,
      pub model: String,
      pub has_api_key: bool,
      pub masked_api_key: String,  // 例: "sk-****9f2a"；无 Key 时为 ""
      pub timeout_secs: u32,
  }
  ```
- **前端保存/测试入参 (`SaveAiConfigInput`)**：
  ```rust
  pub struct SaveAiConfigInput {
      pub enabled: bool,
      pub provider_preset: String,
      pub base_url: String,
      pub model: String,
      /// None = 保持磁盘已有加密 Key 不变；Some("") = 清空已有 Key；Some("sk-...") = 覆盖加密新 Key
      pub api_key: Option<String>,
      pub timeout_secs: Option<u32>,
  }
  ```
  > **容错约定**：若用户将 `ai_config.json` 复制到其他电脑/账户导致 `CryptUnprotectData` 解密失败，后端自动将该字段视作未配置 Key（`has_api_key = false`），不抛崩溃异常，并在调用时提示重新输入 API Key。

#### 3. 脱敏特征结构增强 (`SanitizedDirFeatures`)

在既有 `l3_advisor.rs` 基础上完善两处事实精度（依然 100% 零文件内容、零个人文档文件名、零系统用户名）：
```rust
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedDirFeatures {
    pub masked_rel_path: String,          // 例: "%LOCALAPPDATA%/Acme/ShaderCache"
    pub total_size_bytes: u64,            // 目录物理总占用字节数（纯汇总数值，辅助判断体量）
    pub file_count: u64,                  // 内部文件总数
    pub child_dir_names: Vec<String>,     // 最多前 15 个一级子目录名（每个子目录名同样过一次用户名 <USER> 脱敏）
    pub top_extensions: Vec<(String, f32)>, // Top 3 文件扩展名及百分比
    pub pe_company: Option<String>,       // L2 提取到的 PE 厂商名（无则为 None）
    pub pe_product: Option<String>,       // L2 提取到的非空产品名（修正原空字符串为 None）
    pub days_since_modified: u32,         // 距最近修改天数
}
```
> **增强细节**：对 `child_dir_names` 中的每一项同样执行 `anchors.user_name` 大小写不敏感替换为 `<USER>`，防止某些软件以当前 Windows 用户名命名子文件夹时泄露用户名。

#### 4. `SemanticSource` 与 `SemanticInfo` 扩展

- `SemanticSource` 新增枚举变体 `L3Ai`（序列化为 `"l3Ai"`，前端 `WikiCard.vue` 来源徽章渲染为 `"🤖 L3 AI 智能顾问"`）。
- `SemanticInfo` 新增可选字段 `#[serde(default)] pub ai_advice_level: Option<AiAdviceLevel>`，其中：
  ```rust
  #[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
  #[serde(rename_all = "camelCase")]
  pub enum AiAdviceLevel {
      SafeCache,    // AI 评估偏向缓存/临时文件/残留垃圾
      CautionData,  // AI 评估偏向用户数据/配置/存档
      CoreSystem,   // AI 评估偏向软件核心运行组件/系统文件
      Unknown,      // AI 也无法确切定性
  }
  ```
  前端据此在卡片上展示明确的 AI 建议提示条（例如 `SafeCache` 显示“🤖 AI 评估：疑似缓存或残留，确认无用后可移入回收站”；`CautionData` 显示“🤖 AI 评估：可能含配置或个人业务数据，建议保留或人工核实”；`CoreSystem` 显示“🤖 AI 评估：软件运行组件，直接删除可能导致对应程序异常”）。

#### 5. 新增 5 个 Tauri IPC Commands

1. `get_ai_config() -> Result<AiConfigView, String>`：读取当前 AI 配置脱敏视图。
2. `save_ai_config(input: SaveAiConfigInput) -> Result<AiConfigView, String>`：校验 URL 格式、DPAPI 加密 API Key 并原子写入 `ai_config.json`。
3. `test_ai_connection(input: SaveAiConfigInput) -> Result<AiConnectionTestResult, String>`：使用表单当前参数（若 `input.api_key` 为 `None` 则回退解密磁盘已存 Key）向目标端点发送轻量探测请求，返回 `{ latencyMs: number, modelEcho: string }` 或可读中文错误原因。
4. `get_node_sanitized_features(node_id: u32) -> Result<SanitizedDirFeatures, String>`：获取后端真实构造的脱敏特征对象，供前端“查看实际发送的脱敏特征”面板展示。
5. `analyze_node_with_ai(node_id: u32, force_refresh: bool) -> Result<NodeWikiDetail, String>`：执行单节点 L3 AI 分析（优先查本地缓存，`force_refresh == true` 时强制走网络刷新），完成安全钳制后更新内存树与本地缓存，返回最新 `NodeWikiDetail`。（共 5 个职责单一的轻量命令）。

---

### 5.3 Base URL 归一化、Prompt 协议与鲁棒解析

1. **Base URL 智能归一化**：
   - 去首尾空格与末尾 `/`。
   - 仅允许 `http://` 或 `https://` 协议头，其余拒绝并报错。
   - 若已以 `/chat/completions` 结尾 → 原样使用；
   - 若路径部分已以 `/v1`、`/v2`、`/v3`、`/v4`（如智谱 `/api/paas/v4`、百炼 `/compatible-mode/v1`）结尾 → 追加 `/chat/completions`；
   - 否则（如用户只填了 `https://api.deepseek.com` 或 `http://127.0.0.1:11434`）→ 自动追加 `/v1/chat/completions`。

2. **Prompt 与结构化输出协议**：
   - 请求体遵循标准 OpenAI `POST /chat/completions` 格式：`{ model, temperature: 0.2, max_tokens: 450, messages: [system, user] }`（不强绑 `response_format: { type: "json_object" }`，因为部分开源模型或兼容网关在传该字段时会报 `400 Bad Request`，改由 System Prompt 严格约束 + 后端鲁棒 JSON 提取器兜底，兼容性 100%）。
   - **System Prompt 核心指令**：扮演 Windows 磁盘目录安全分析专家，仅根据提供的脱敏目录结构元数据推断该文件夹所属软件、具体作用与删除后果，面向普通电脑用户用通俗直白的简体中文作答，不确定时诚实标注 `unknown` 并倾向保守保护，**仅输出单行合法 JSON 对象**：
     ```json
     {
       "displayName": "简短中文目录名（15字以内）",
       "vendor": "推测所属软件或厂商名，未知则为 null",
       "adviceLevel": "safeCache | cautionData | coreSystem | unknown",
       "whatIsIt": "通俗解释它是干什么的（30~80字）",
       "impactOfDelete": "通俗解释删了会怎样及操作建议（30~80字）"
     }
     ```
   - **鲁棒 JSON 响应提取器**：
     - 从 `choices[0].message.content`（若为空则兼容读取部分模型的 `reasoning_content` 后正文）中：
     - 先剥离 `<think>...</think>` 思考块；
     - 剥离 ` ```json ... ``` ` 代码围栏；
     - 定位最外层 `{` 到匹配的 `}` 截取子串做 `serde_json::from_str`；
     - 对输出字段做长度截断与空值兜底（防止异常超长文本撑破 UI 卡片）。

---

### 5.4 防幻觉风险映射与安全钳制矩阵（Safety Clamping）

AI 返回结果写回节点前，必须经过纯函数 `apply_l3_safety_clamp`（含**子树递归受保护检测 `has_protected_descendant`**）强制裁决：

- **子树向上保护传染判定（`has_protected_descendant(store, node_id)`）**：递归检查当前目录的所有子孙节点，若存在任一子孙节点满足以下条件之一：
  1. `risk_level` 为 `Red`、`RecycleBin`、`Yellow::GuideOnly` 或 `Yellow::SystemCleanTool`（例如父目录 `%LOCALAPPDATA%\Microsoft\Edge` 下含 L1 `Red` 书签密码库 `User Data`，或自定义父目录下含微信 `FP_WECHAT_X` 聊天记录）；
  2. `is_reparse_point == true`；
  3. 已被 L1 规则显式定性（`source` 为 `L1Builtin` 或 `L1Fingerprint`）——防止对顶层聚合容器整夹回收误伤内部细分规则单元；
  则视为**含受保护子树**，严禁解锁父目录整夹回收权限。

| 节点前提条件 | AI 返回 `adviceLevel` | 最终写入节点的 `RiskLevel` | 前端卡片允许的操作动作 |
| :--- | :--- | :--- | :--- |
| 命中 `assert_not_hardcoded_forbidden` 红区，或节点原为 `Red` / `RecycleBin` / `VirtualUnaccounted`，或 `is_reparse_point == true`，**或 `has_protected_descendant == true`（含受保护/L1 子树）** | 任意值 | **保持保护态**（原 `Red` 仍为 `Red`，其余锁为 `Unknown`） | 物理禁删（仅展示解读文案，不开放任何移入回收站按钮） |
| 内部无受保护子树的普通真实目录（原为 `Unknown` 或 `L2`） | `SafeCache` | **`Yellow { action: ConfirmRecycle }`**（**上限封顶，绝不升 `Green`**） | 开放右侧 `[⚠️ 移入回收站（需二次确认）]`，**不进底部纯绿购物车** |
| 内部无受保护子树的普通真实目录（原为 `Unknown` 或 `L2`） | `CautionData` / `CoreSystem` / `Unknown` | **`Unknown`**（若原 L2 已是 `Yellow::ConfirmRecycle` 且 AI 判为 `CoreSystem`/`CautionData`，则**收紧回 `Unknown`** 防止误删！） | 只读保护，仅开放 `[📂 打开文件夹自己看看]` |

> **关键亮点**：
> 1. **防父容器连坐误删**：即使对 `AppData\Local\Microsoft` 等中间父目录调用 AI 且大模型幻觉返回 `SafeCache`，因子树含 L1 受保护节点，也会被硬性钳制为只读 `Unknown`。
> 2. **双向纠偏保护**：当 L2 曾因“未查到卸载注册表”把某个免安装绿色工作软件标为“疑似残留（`Yellow::ConfirmRecycle`）”，而 AI 识别出它是便携软件核心程序或用户数据（`CoreSystem` / `CautionData`）时，安全钳制自动将其收紧为只读保护（`Unknown` 并清除 `is_suspected_residual` 误报），做到“宁可收紧保护，绝不越界放行”。

---

### 5.5 交互流程、视口同步与界面状态

1. **顶部栏 (`TopHeader.vue`)**：
   - 在 `📜 历史记录` 按钮右侧增加 `🤖 AI 设置` 按钮；若 `enabled && isConfigured` 显示翠绿状态点，否则显示浅灰状态点。
2. **AI 设置弹窗 (`AiSettingsModal.vue`)**：
   - 顶部带 `启用 AI 智能目录顾问` 开关（默认开启；关闭时保留已加密保存的 API Key，仅隐藏卡片 AI 入口并暂停缓存回填）。
   - 提供服务商预设标签组（DeepSeek / 通义千问 / 硅基流动 / OpenAI / Ollama 本地 / 自定义），切换预设时自动填充对应默认 `Base URL` 与推荐 `Model`（用户可随时手动改写）。
   - API Key 输入框支持密码遮罩，已保存 Key 时 placeholder 显示 `已加密保存 (sk-****xxxx)，留空则保持不变` 并附带“清空密钥”小按钮。
   - 底部提供 `[🔌 测试连接]` 与 `[💾 保存配置]`，底部附一行隐私承诺说明：“密钥经 Windows 系统 DPAPI 加密存储于本机；AI 分析仅发送脱敏目录结构，绝不读取任何文件内容。”
3. **右侧百科卡片 (`WikiCard.vue`)**：
   - **入口可见性**：当 `aiConfig.enabled === true`、选中节点为真实目录（`kind === 'directory'`）且 `semantic.source` 为 `unclassified`、`l2Registry`、`l2PeSignature` 或 `l3Ai`（且当前风险非 `Red` / `RecycleBin` / `Yellow::GuideOnly` / `Yellow::SystemCleanTool`）时，展示 AI 顾问区域：
     - 未分析过时：展示 `[✨ 让 AI 分析这个文件夹的作用]`（若 `isConfigured === false`，点击后直接弹出 `AiSettingsModal` 并轻提示“请先配置大模型接口”）。
     - 分析进行中：按钮显示加载态 `⏳ AI 正在分析目录特征...`（防重复点击，支持切换查看其他节点互不卡死）。
     - 已由 AI 分析（`source === 'l3Ai'`）：展示 AI 风险评估提示条，卡片保留轻量 `[🔄 重新分析]` 按钮。
   - **脱敏特征透明折叠面板**：在 AI 按钮旁提供 `[👁️ 查看发送给 AI 的脱敏特征]` 切换开关，展开后调用 `get_node_sanitized_features` 展示后端真实脱敏特征（脱敏路径、子目录列表、扩展名占比），兑现零隐私黑盒承诺。
4. **树图视口穿透保护与分析后同步 (`viewport.rs` & `scanStore.ts`)**：
   - **容器穿透保护**：在 `store/viewport.rs` 中，若目录属于已知中间容器（`Users`/`<当前用户>`/`AppData`/`Local`/`Roaming`/`LocalLow`/`Default`/`Microsoft`/`Google`/`Tencent`）或其子树内包含任何 L1 已分类节点，即便该目录自身被标记为 `SemanticSource::L3Ai`，视口构建仍继续向下穿透，不会将其封顶为大色块吞没内部子项；而内部无 L1 节点的独立未知软件目录在 `L3Ai` 定性后正常封顶为一个语义完整的色块（仍支持下钻）。
   - **前端刷新**：单节点 `analyze_node_with_ai` 完成后，`scanStore` 更新 `selectedNodeDetail` 并调用一次 `get_treemap_viewport(currentFocusId)`（纯内存 `< 1ms`）同步刷新树图色块颜色与中文标题。
5. **重扫与本地缓存联动**：
   - 当 `aiConfig.enabled == true` 时，扫描完成执行完 `apply_l1_classification` 后，遍历仍处于 `Unclassified` 的真实目录，比对内存中的 `AiAdviceCache`（以小写规范化的 `masked_rel_path` 为键）：命中则应用缓存的 `AiAdviceResult` + `apply_l3_safety_clamp` 零联网回填历史解读成果。

---

## 六、 留给实现阶段决定的工程细节（Builder's Scope）

以下实现细节不影响产品边界，由开发计划与编码阶段按 KISS 原则直接裁定：
- WinHTTP 句柄的 RAII `Drop` 包装结构体命名及 UTF-16 宽字符转换辅助函数复用（复用 `privilege::to_wide_null`）；
- `ai_cache.json` 的原子写文件实现（写 `.tmp` 后 `std::fs::rename` 覆盖，防止断电半截损坏）；
- Tailwind CSS 在弹窗与徽章上的具体间距、配色微调（与现有 `CleanupModals.vue` 和 `WikiCard.vue` 视觉语言保持统一）；
- 单元测试中通过注入 Mock `AiDirectoryAdvisor` / 本地回环 Socket 验证超时、非法 JSON、` `<think>` ` 标签剥离、DPAPI 加解密往返及安全钳制矩阵。
