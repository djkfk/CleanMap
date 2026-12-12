# 明白清 ClearMap —— L3 AI 智能目录顾问实施计划（Implementation Plan）

> **执行指引**：按 TDD 与原子任务顺序推进，可选择 `superpowers:subagent-driven-development`（逐任务独立子代理实现与双阶段审查）或 `superpowers:executing-plans`（当前会话连续推进）。所有步骤采用 `- [ ]` 复选框追踪。

**目标（Goal）**：基于 Rust 原生 WinHTTP + Windows DPAPI + 本地持久化缓存，为 ClearMap 实装通用 OpenAI 兼容大模型（BYOK + 本地 Ollama）L3 目录顾问，按需分析未知目录与 L2 目录的用途与删除影响，同时严格守住脱敏隐私与防误删红线。

**架构摘要（Architecture）**：在现有 `windows = "0.58"` crate 上按需开启 `Win32_Networking_WinHttp` 与 `Win32_Security_Cryptography`，零新增第三方 Cargo 依赖；后端统一收口 DPAPI 密钥加解密、脱敏特征构造、OpenAI 兼容请求、鲁棒 JSON 解析、子树保护向上传染钳制与 `ai_cache.json` 缓存；前端提供 `AiSettingsModal` 配置弹窗、顶部状态入口与 `WikiCard` 按需解读及脱敏特征透明展示。

**技术栈（Tech Stack）**：Rust 2021 (`tauri v2`, `windows 0.58`, `serde`, `serde_json`, `parking_lot`) · Frontend (`Vue 3.5+`, `TypeScript 5.x`, `Pinia`, `Tailwind CSS`, `Vitest`, `@vue/test-utils`)。

**关联设计规格（Spec）**：[2026-12-12-l3-ai-advisor-design.md](../specs/2026-12-12-l3-ai-advisor-design.md)

---

## 全局约束（Global Constraints）

以下硬约束源自设计规范，隐式适用于本计划每一个 Task：
- **零新增第三方依赖**：不得向 `src-tauri/Cargo.toml` 添加 `reqwest` / `ureq` / `openssl` / `rustls` 等外部网络 crate，仅在 `[dependencies.windows]` 中开启 `"Win32_Networking_WinHttp"` 与 `"Win32_Security_Cryptography"`，单文件体积保持 `≤ 10 MB`。
- **绝对隐私边界**：仅允许向大模型发送 `SanitizedDirFeatures`（脱敏相对路径、总大小、文件数、最多 15 个已脱敏子目录名、Top 3 扩展名占比、非空 PE 签名、未修改天数），**严禁读取任何文件内容、严禁携带真实 Windows 用户名**。
- **防幻觉安全红线**：AI 判定为 `SafeCache` 的普通真实目录最高仅映射为 `RiskLevel::Yellow { action: YellowAction::ConfirmRecycle }`，**严禁生成 `RiskLevel::Green`**；凡命中 `HardcodedGuard`、重解析点或子树含受保护/L1 节点的父容器，强制钳制为只读保护。
- **非阻塞锁纪律**：WinHTTP 网络调用在 `tauri::async_runtime::spawn_blocking` 中执行，网络等待期间**严禁持有 `AppState.tree` 读写锁**；结果写回前必须校验扫描代次（`scan_id`）与路径未变。
- **数据收敛与密钥安全**：配置与缓存统一存于 `%LOCALAPPDATA%\ClearMap\`（`ai_config.json`、`ai_cache.json`）；API Key 经 DPAPI 加密后以十六进制存储，前端 DTO 永不暴露明文 Key。
- **Rust 编译环境**：执行 `cargo` 命令时沿用本机环境（若 `cargo` 未在默认 PATH 中，参考 `D:\.cargo\bin` / `RUSTUP_HOME=D:\.rustup`）。

---

## 重点审查防线（Review Focus）

以下 5 类高危输入与边界故障场景必须在对应 Task 的自动化测试中钉死断言：
1. **父容器子树藏有 L1 禁区时的 AI 误判**：对 `%LOCALAPPDATA%\Microsoft\Edge`（其子目录 `User Data` 为 L1 `Red`）返回 `SafeCache` 时，必须触发子树保护向上传染钳制为只读 `Unknown`（归属 Task 3）。
2. **中间层容器标记 `L3Ai` 后的树图穿透吞块**：`Microsoft` 等容器被 `L3Ai` 解读后，`build_semantic_viewport` 仍须穿透展示内部 L1 绿块/红块，不得封顶吞没子项（归属 Task 3）。
3. **推理模型思考块与非规范 JSON 响应**：大模型返回含 `<think>...</think>`、Markdown ` ```json ` 围栏或超长字段时，必须稳定提取合法结构且不崩溃（归属 Task 3）。
4. **跨机复制配置导致 DPAPI 解密失败 & 表单留空更新 Key**：`encrypted_api_key_hex` 损坏或不可解密时优雅降级为 `has_api_key = false`；前端编辑其他字段且 `api_key: None` 时绝不误删原密钥（归属 Task 1）。
5. **AI 请求飞行途中用户触发重扫或关闭 AI 开关**：请求返回时若 `scan_id` 已推进，仅写入本地缓存而绝不覆写新内存树中同索引节点；`enabled == false` 时后端直接拒绝请求并跳过扫描缓存回填（归属 Task 4）。

---

## 文件职责映射（File Structure）

| 文件 | 操作 | 核心职责 |
| :--- | :---: | :--- |
| `src-tauri/Cargo.toml` | 修改 | 在 `windows` 依赖开启 `Win32_Networking_WinHttp`、`Win32_Security_Cryptography` |
| `src-tauri/src/models.rs` | 修改 | 新增 `SemanticSource::L3Ai`、`AiAdviceLevel`、`SemanticInfo.ai_advice_level`、AI 配置/测试 DTO |
| `src-tauri/src/classifier/ai_storage.rs` | 新建 | DPAPI 加解密、Key 掩码、`ai_config.json` 原子读写、`ai_cache.json` 500 条上限持久化 |
| `src-tauri/src/classifier/winhttp_client.rs` | 新建 | URL 校验与智能归一化、WinHTTP RAII 同步 POST JSON、系统代理与超时/状态码错误可读化 |
| `src-tauri/src/classifier/l3_advisor.rs` | 修改 | 增强 `SanitizedDirFeatures`、实现 `OpenAiCompatibleAdvisor`、鲁棒 JSON 解析、`apply_l3_safety_clamp` 与子树检测 |
| `src-tauri/src/classifier/mod.rs` | 修改 | 导出 `ai_storage` 与 `winhttp_client` 模块 |
| `src-tauri/src/store/viewport.rs` | 修改 | `L3Ai` 容器穿透保护（系统容器或含 L1 子树时保持自动向下穿透） |
| `src-tauri/src/commands.rs` & `src-tauri/src/lib.rs` | 修改 | 挂载 AI 配置/缓存状态、注册 5 个 IPC 命令、扫描完成零联网缓存回填 |
| `src/types/ipc.ts` & `src/api/tauri.ts` | 修改 | 同步前端 TS 契约与 5 个 IPC 调用封装 |
| `src/stores/scanStore.ts` | 修改 | 管理 `aiConfig`、`aiSettingsOpen`、`aiAnalyzingNodeId` 与单节点分析后的视口/详情同步 |
| `src/components/AiSettingsModal.vue` | 新建 | AI 开关、6 套服务商预设模板、Base URL/Model/Key 表单、测试连接与保存弹窗 |
| `src/components/TopHeader.vue` & `src/App.vue` | 修改 | 顶部栏新增 `🤖 AI 设置` 状态按钮并挂载设置弹窗 |
| `src/components/WikiCard.vue` | 修改 | 升级 L3 AI 按需分析按钮、AI 评估提示条、重新分析按钮与真实后端脱敏特征折叠面板 |

---

### Task 1：Windows 特性启用、AI 领域模型与 DPAPI 配置/缓存持久化

**Files:**
- Modify: `src-tauri/Cargo.toml:23-42`
- Modify: `src-tauri/src/models.rs:39-80`
- Modify: `src-tauri/src/classifier/mod.rs`
- Create: `src-tauri/src/classifier/ai_storage.rs`

**Interfaces:**
- Consumes: `crate::models::{AiAdviceLevel, AiConfigView, SaveAiConfigInput}`
- Produces:
  - `models::SemanticSource::L3Ai`（serde `"l3Ai"`）
  - `models::AiAdviceLevel::{SafeCache, CautionData, CoreSystem, Unknown}`
  - `models::SemanticInfo.ai_advice_level: Option<AiAdviceLevel>`（`#[serde(default)]`）
  - `models::{AiConfigView, SaveAiConfigInput, AiConnectionTestResult}`
  - `ai_storage::{StoredAiConfig, CachedAiAdvice, AiAdviceCache}`
  - `ai_storage::{dpapi_encrypt_hex, dpapi_decrypt_hex, mask_api_key, default_ai_storage_dir}`
  - `ai_storage::{load_ai_config, save_ai_config_with_input, resolve_effective_api_key, to_config_view}`
  - `ai_storage::{load_ai_cache, save_ai_cache, normalize_cache_key}`

- [ ] **Step 1: 在 `Cargo.toml` 启用 Win32 特性并在 `models.rs` 添加 AI 枚举与 DTO**
  在 `src-tauri/Cargo.toml` 的 `[dependencies.windows].features` 添加 `"Win32_Networking_WinHttp"` 与 `"Win32_Security_Cryptography"`。
  在 `src-tauri/src/models.rs` 扩展 `SemanticSource::L3Ai`、`AiAdviceLevel`、`SemanticInfo.ai_advice_level`（`#[serde(default)]`，`Default` 为 `None`），并定义 `AiConfigView`、`SaveAiConfigInput`、`AiConnectionTestResult`（全部 `#[serde(rename_all = "camelCase")]`），确保已有构造 `SemanticInfo` 的测试与代码补齐 `ai_advice_level: None`。

- [ ] **Step 2: 在 `ai_storage.rs` 编写失败单元测试**
  覆盖以下测试并注册到 `classifier/mod.rs`：
  - `test_dpapi_roundtrip_and_corrupted_hex_graceful_fallback`：验证任意 UTF-8 密钥经 `dpapi_encrypt_hex` → `dpapi_decrypt_hex` 还原一致，且非法/篡改密文返回 `None` 不 panic。
  - `test_mask_api_key_variants`：验证 `"" -> ""`、`"123456" -> "****"`、`"sk-1234567890abcd" -> "sk-****abcd"`。
  - `test_save_config_key_three_states_and_ollama_ready`：验证 `Some("sk-abc12345")` 加密保存后，再次传入 `api_key: None` 保留原加密密钥、传入 `Some("")` 清空密钥；`provider_preset = "ollama"` 无 Key 时 `is_configured == true`，`deepseek` 无 Key 时 `is_configured == false`；首次无配置文件时默认 `enabled == true`。
  - `test_ai_cache_evicts_oldest_over_500_and_resets_corrupted_json`：验证写入 505 条记录后保留最新 500 条；磁盘写入损坏 JSON 时 `load_ai_cache` 返回空缓存不报错。

- [ ] **Step 3: 运行测试验证编译或初始失败**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml ai_storage`
  Expected: FAIL（`ai_storage` 函数未实现）

- [ ] **Step 4: 实现 `src-tauri/src/classifier/ai_storage.rs`**
  - DPAPI 使用 `CryptProtectData` / `CryptUnprotectData`（flags 传 `CRYPTPROTECT_UI_FORBIDDEN`）并在解密/加密后通过 `LocalFree` 释放系统分配的 `pbData` 缓冲区。
  - `ai_config.json` 与 `ai_cache.json` 采用同目录写 `.tmp` 后 `std::fs::rename` 原子落盘；`timeout_secs` 统一钳制在 `5..=120`（默认 `25`）。
  - `normalize_cache_key(masked_rel_path)` 统一转小写、斜杠转 `/` 并去尾部斜杠。

- [ ] **Step 5: 运行测试与全量 Rust 测试确认通过**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml`
  Expected: 所有新增与既有测试 PASS

- [ ] **Step 6: 提交 Task 1**
  `git add src-tauri/Cargo.toml src-tauri/src/models.rs src-tauri/src/classifier/mod.rs src-tauri/src/classifier/ai_storage.rs`（及补齐 `ai_advice_level: None` 的既有文件）
  `git commit -m "feat(ai): add Win32 crypto/http features, AI models and DPAPI config/cache storage"`

---

### Task 2：原生 WinHTTP OpenAI 兼容客户端 (`winhttp_client.rs`)

**Files:**
- Create: `src-tauri/src/classifier/winhttp_client.rs`
- Modify: `src-tauri/src/classifier/mod.rs`

**Interfaces:**
- Consumes: `crate::privilege::to_wide_null`
- Produces:
  - `winhttp_client::HttpError::{InvalidUrl(String), Transport(String), Timeout, HttpStatus { status: u16, body_snippet: String }}`（实现 `Display` 输出可读中文错误信息）
  - `winhttp_client::ParsedEndpoint { is_https: bool, host: String, port: u16, path_and_query: String }`
  - `winhttp_client::normalize_chat_completions_url(base_url: &str) -> Result<String, HttpError>`
  - `winhttp_client::parse_endpoint(url: &str) -> Result<ParsedEndpoint, HttpError>`
  - `winhttp_client::post_json(url: &str, api_key: Option<&str>, body_json: &str, timeout_secs: u32) -> Result<String, HttpError>`

- [ ] **Step 1: 在 `winhttp_client.rs` 编写失败单元测试**
  - `test_normalize_chat_completions_url_matrix`：验证：
    - `"https://api.deepseek.com"` → `"https://api.deepseek.com/v1/chat/completions"`
    - `"https://api.deepseek.com/v1/"` → `"https://api.deepseek.com/v1/chat/completions"`
    - `"https://dashscope.aliyuncs.com/compatible-mode/v1"` → `"https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions"`
    - `"https://open.bigmodel.cn/api/paas/v4"` → `"https://open.bigmodel.cn/api/paas/v4/chat/completions"`
    - `"https://example.com/custom/chat/completions"` → 原样返回
    - `"http://127.0.0.1:11434"` → `"http://127.0.0.1:11434/v1/chat/completions"`
    - `"ftp://example.com"` / `""` → 返回 `Err(HttpError::InvalidUrl(_))`
  - `test_winhttp_post_json_against_local_loopback_server`：在测试内启动 `std::net::TcpListener::bind("127.0.0.1:0")` 桩服务，分别验证：
    1. 成功 `200 OK` 时校验收到的 `POST` 路径、`Content-Type: application/json`、`Authorization: Bearer test-token` 及返回 JSON 正文；
    2. 不传 `api_key`（Ollama 模式）时不发送 `Authorization` 头；
    3. 服务端返回 `401 Unauthorized` 时返回 `Err(HttpError::HttpStatus { status: 401, .. })` 且错误文本含中文鉴权提示。

- [ ] **Step 2: 运行测试验证初始失败**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml winhttp_client`
  Expected: FAIL

- [ ] **Step 3: 实现 `src-tauri/src/classifier/winhttp_client.rs`**
  - 使用 RAII 结构体 `WinHttpHandle(*mut c_void)` 在 `Drop` 中自动调用 `WinHttpCloseHandle`，保证任意早退路径零句柄泄漏。
  - `WinHttpOpen` 使用 `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`（失败回退 `WINHTTP_ACCESS_TYPE_DEFAULT_PROXY`）继承 Windows 系统代理；`WinHttpSetTimeouts` 设置解析 5000ms、连接 8000ms、发送 10000ms、接收 `timeout_secs * 1000`ms。
  - HTTPS 请求传入 `WINHTTP_FLAG_SECURE`；循环 `WinHttpQueryDataAvailable` + `WinHttpReadData` 读取完整 UTF-8 响应（设置单次响应体上限 2 MB 防止恶意超大包 OOM）；查询 `WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER` 区分 2xx 与非 2xx 错误。

- [ ] **Step 4: 运行测试确认通过**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml winhttp_client`
  Expected: PASS（含真实 WinHTTP 回环通信验证）

- [ ] **Step 5: 提交 Task 2**
  `git add src-tauri/src/classifier/winhttp_client.rs src-tauri/src/classifier/mod.rs`
  `git commit -m "feat(ai): implement native WinHTTP OpenAI-compatible JSON client"`

---

### Task 3：L3 脱敏特征增强、鲁棒解析、子树防幻觉安全钳制与容器穿透保护

**Files:**
- Modify: `src-tauri/src/classifier/l3_advisor.rs`
- Modify: `src-tauri/src/store/viewport.rs:9-54`

**Interfaces:**
- Consumes:
  - `crate::classifier::winhttp_client::{normalize_chat_completions_url, post_json, HttpError}`
  - `crate::cleaner::guard::assert_not_hardcoded_forbidden`
  - `crate::models::{AiAdviceLevel, NodeKind, RiskLevel, SemanticInfo, SemanticSource, YellowAction}`
- Produces:
  - `l3_advisor::SanitizedDirFeatures`（含 `total_size_bytes: u64`, `file_count: u64` 及子目录用户名脱敏）
  - `l3_advisor::AiAdviceResult { display_name: String, vendor: Option<String>, advice_level: AiAdviceLevel, what_is_it: String, impact_of_delete: String }`
  - `l3_advisor::OpenAiCompatibleAdvisor::new(base_url, model, api_key, timeout_secs)`
  - `l3_advisor::parse_ai_advice_from_chat_response(raw_http_body: &str) -> Result<AiAdviceResult, AdvisorError>`
  - `l3_advisor::has_protected_descendant(store: &TreeStore, id: NodeId) -> bool`
  - `l3_advisor::apply_l3_safety_clamp(store: &TreeStore, id: NodeId, anchors: &AnchorMap, advice: &AiAdviceResult) -> SemanticInfo`
  - `l3_advisor::test_openai_connection(base_url: &str, model: &str, api_key: Option<&str>, timeout_secs: u32) -> Result<AiConnectionTestResult, AdvisorError>`

- [ ] **Step 1: 在 `l3_advisor.rs` 与 `viewport.rs` 编写失败单元测试**
  - `l3_advisor.rs` 新增测试：
    - `test_sanitized_features_strips_username_in_children_and_omits_empty_pe_product`：验证子目录名中的真实用户名（大小写混写）被替换为 `<USER>`、未命中 L2 时 `pe_product == None`、`total_size_bytes` 与 `file_count` 准确填充。
    - `test_parse_ai_advice_strips_think_tags_and_markdown_fences`：验证包含 `<think>推理过程</think>\n\`\`\`json\n{...}\n\`\`\`` 的响应能正确解析出 `AiAdviceResult`，且非法 JSON 返回 `Err(AdvisorError::InvalidResponse(_))`。
    - `test_safety_clamp_caps_safe_cache_to_yellow_and_blocks_protected_subtree`：验证 4 个核心断言：
      1. 普通未知目录 + `SafeCache` → `RiskLevel::Yellow { action: YellowAction::ConfirmRecycle }`（**绝非 `Green`**）且 `source == SemanticSource::L3Ai`；
      2. 父目录 `%LOCALAPPDATA%\Microsoft\Edge` 下含 L1 `Red` 子目录 `User Data` + AI 误判 `SafeCache` → 触发 `has_protected_descendant`，强锁为 `RiskLevel::Unknown`；
      3. 命中 `HardcodedGuard` 或 `is_reparse_point == true` + `SafeCache` → 强锁保护态；
      4. 原 L2 误报 `is_suspected_residual = true`（`Yellow::ConfirmRecycle`）+ AI 判定 `CoreSystem` → 自动收紧回 `RiskLevel::Unknown` 且 `is_suspected_residual = false`。
  - `viewport.rs` 新增测试：
    - `test_viewport_keeps_penetrating_l3_parent_container_with_l1_descendants`：把 `%LOCALAPPDATA%\Microsoft\Edge` 标记为 `SemanticSource::L3Ai` 后，确认 `build_semantic_viewport(&store, root)` 仍穿透展示其内部的 `User Data` (`Red`) 与 `Windows\Temp` (`Green`)，不吞没业务子块；而纯未知无 L1 子孙的独立软件目录标记 `L3Ai` 后正常封顶为一个语义块。

- [ ] **Step 2: 运行测试验证初始失败**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml l3_advisor` 与 `cargo test --manifest-path src-tauri/Cargo.toml viewport`
  Expected: FAIL

- [ ] **Step 3: 实现 `l3_advisor.rs` 与 `viewport.rs` 更新**
  - 在 `l3_advisor.rs` 实现 `OpenAiCompatibleAdvisor`（System Prompt 强制要求简体中文通俗解释与严格单行 JSON；`temperature: 0.2`, `max_tokens: 450`；字符长度截断保护：`display_name <= 40` 字符、`what_is_it <= 240` 字符、`impact_of_delete <= 240` 字符）。
  - 实现 `test_openai_connection` 发送极简探测消息（`max_tokens: 32`）并统计耗时毫秒数。
  - 在 `store/viewport.rs` 中调整 `is_transparent_container_name`：当 `node.semantic.source == SemanticSource::L3Ai` 时，若节点名为系统/厂商中间层（`Users`/`<user>`/`AppData`/`Local`/`Roaming`/`LocalLow`/`Default`/`Microsoft`/`Google`/`Tencent`）或子树含任何 `L1Builtin`/`L1Fingerprint`/`SystemVirtual` 节点，仍返回 `true` 保持自动穿透。

- [ ] **Step 4: 运行全量 Rust 测试确认通过**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml`
  Expected: PASS

- [ ] **Step 5: 提交 Task 3**
  `git add src-tauri/src/classifier/l3_advisor.rs src-tauri/src/store/viewport.rs`
  `git commit -m "feat(ai): implement OpenAI advisor, robust JSON parser, subtree safety clamp and viewport guard"`

---

### Task 4：后端 `AppState` 集成、5 个 AI IPC 命令与扫描缓存回填

**Files:**
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 (`ai_storage`) + Task 3 (`l3_advisor`)
- Produces（供前端调用的 5 个 Tauri IPC 命令）:
  - `get_ai_config() -> Result<AiConfigView, String>`
  - `save_ai_config(input: SaveAiConfigInput) -> Result<AiConfigView, String>`
  - `async test_ai_connection(input: SaveAiConfigInput) -> Result<AiConnectionTestResult, String>`
  - `get_node_sanitized_features(node_id: u32) -> Result<SanitizedDirFeatures, String>`
  - `async analyze_node_with_ai(node_id: u32, force_refresh: bool) -> Result<NodeWikiDetail, String>`

- [ ] **Step 1: 在 `commands.rs` 编写后端流程单元测试（抽取纯业务逻辑辅助函数可不依赖 Tauri Runtime 实测）**
  抽取可测核心函数：
  - `apply_cached_ai_enrichment(store: &mut TreeStore, anchors: &AnchorMap, cache: &AiAdviceCache) -> usize`
  - `commit_ai_advice_to_tree(tree_lock: &RwLock<Option<TreeStore>>, expected_scan_id: u64, current_scan_id: &AtomicU64, node_id: NodeId, expected_path: &str, anchors: &AnchorMap, advice: &AiAdviceResult) -> Option<NodeWikiDetail>`
  编写失败测试：
  - `test_scan_cache_enrichment_fills_unclassified_and_skips_l1_and_red`：验证缓存命中 `Unclassified` 目录时自动应用 `apply_l3_safety_clamp` 回填，绝不覆盖 `L1Builtin`/`Red` 节点。
  - `test_commit_ai_advice_skips_stale_scan_id_without_corrupting_new_tree`：验证当 `current_scan_id` 已变化或节点路径变化时安全跳过写回返回 `None`。

- [ ] **Step 2: 运行测试验证初始失败**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml commands::tests`
  Expected: FAIL

- [ ] **Step 3: 完善 `AppState`、5 个 IPC 命令与 `lib.rs` 注册**
  - `AppState` 新增 `ai_storage_dir: PathBuf`、`ai_config: RwLock<StoredAiConfig>`、`ai_cache: RwLock<AiAdviceCache>` 与 `current_scan_id: Arc<AtomicU64>`（记录当前挂在 `tree` 上的有效扫描代次）。
  - `start_scan` 线程在 `apply_l1_classification` 之后、写入 `app_state.tree` 之前：若 `app_state.ai_config.read().enabled` 为 `true`，调用 `apply_cached_ai_enrichment` 零联网回填历史 AI 结果。
  - `analyze_node_with_ai` 执行严格前置门控与无锁网络流程：
    1. 校验 `config.enabled`（关闭时返回 `"AI 目录顾问已关闭，请在顶部【AI 设置】中开启"`）及 `is_configured`；
    2. 短暂读锁提取 `SanitizedDirFeatures`、`full_path`、`scan_id` 并拒绝 `VirtualUnaccounted` / `LargeFile` / `Red` / `RecycleBin` / `L1Builtin` / `L1Fingerprint` / 根节点；释放读锁；
    3. 若 `!force_refresh` 且 `ai_cache` 命中，直接复用缓存结果免走网络；否则在 `tauri::async_runtime::spawn_blocking` 中调用 `OpenAiCompatibleAdvisor::analyze`；
    4. 成功结果写入 `ai_cache` 并落盘；
    5. 短暂写锁调用 `commit_ai_advice_to_tree` 更新内存树并返回最新 `NodeWikiDetail`（若期间已重扫导致树失效，仍提示结果已缓存请刷新查看）。
  - 在 `src-tauri/src/lib.rs` 的 `tauri::generate_handler!` 注册全部 5 个新命令。

- [ ] **Step 4: 运行全量 Rust 测试与编译校验**
  Run: `cargo test --manifest-path src-tauri/Cargo.toml`
  Expected: PASS（0 warning/error）

- [ ] **Step 5: 提交 Task 4**
  `git add src-tauri/src/commands.rs src-tauri/src/lib.rs`
  `git commit -m "feat(ai): wire L3 AI IPC commands, non-blocking execution and scan cache hydration"`

---

### Task 5：前端 IPC 契约、Pinia 状态管理与 `AiSettingsModal` 配置中心

**Files:**
- Modify: `src/types/ipc.ts`
- Modify: `src/api/tauri.ts`
- Modify: `src/api/tauri.test.ts`
- Modify: `src/stores/scanStore.ts`
- Create: `src/components/AiSettingsModal.vue`
- Create: `src/components/AiSettingsModal.test.ts`
- Modify: `src/components/TopHeader.vue`
- Modify: `src/App.vue`

**Interfaces:**
- Consumes: Task 4 暴露的 5 个 IPC 命令
- Produces:
  - `src/types/ipc.ts`: `SemanticSource` 含 `"l3Ai"`，`AiAdviceLevel`、`SemanticInfo.aiAdviceLevel`、`SanitizedDirFeatures`、`AiConfigView`、`SaveAiConfigInput`、`AiConnectionTestResult`
  - `src/api/tauri.ts`: `IPC_COMMANDS` 新增 5 项及对应 `tauriApi` 方法
  - `scanStore`: `aiConfig`, `aiSettingsOpen`, `aiAnalyzingNodeId`, `openAiSettings()`, `loadAiConfig()`, `saveAiConfig(input)`, `testAiConnection(input)`, `analyzeNodeWithAi(nodeId, forceRefresh?)`

- [ ] **Step 1: 更新 `src/api/tauri.test.ts` 并新建 `src/components/AiSettingsModal.test.ts`（先写失败测试）**
  - `tauri.test.ts`：在契约断言数组中添加 `"get_ai_config"`, `"save_ai_config"`, `"test_ai_connection"`, `"get_node_sanitized_features"`, `"analyze_node_with_ai"`。
  - `AiSettingsModal.test.ts`：mock `tauriApi`，验证：
    1. 切换预设从 `deepseek` 到 `ollama` 时自动填入 `http://127.0.0.1:11434/v1` 与 `qwen2.5:7b`；
    2. 已保存有 Key（`hasApiKey: true`）且用户未输入新密码框点击保存时，提交的 `apiKey` 为 `null`（绝不覆盖原密钥）；
    3. 点击“清空密钥”并保存时，提交 `apiKey: ""`；
    4. 点击“测试连接”调用 `tauriApi.testAiConnection` 并渲染返回的耗时与状态提示。

- [ ] **Step 2: 运行前端测试验证初始失败**
  Run: `pnpm test`
  Expected: FAIL（新增命令与组件尚未实现）

- [ ] **Step 3: 实现类型、API、`scanStore`、`AiSettingsModal.vue`、`TopHeader.vue` 与 `App.vue`**
  - 在 `scanStore.initContext()` 中同步调用 `loadAiConfig()`（测试环境异常静默回退默认 `{ enabled: true, isConfigured: false, ... }`）。
  - `scanStore.analyzeNodeWithAi(nodeId, forceRefresh = false)`：
    - 若 `!aiConfig.value.isConfigured`，打开 `aiSettingsOpen = true` 并弹出 Toast `"请先在 AI 设置中配置大模型接口"`；
    - 调用 `tauriApi.analyzeNodeWithAi(nodeId, forceRefresh)`；成功后若当前仍选中该 `nodeId` 则更新 `selectedNodeDetail`，并调用 `tauriApi.getTreemapViewport(currentFocusId)` 同步刷新树图色块颜色与中文名。
  - `AiSettingsModal.vue`：内置 6 套预设模板（DeepSeek / 通义千问 / 硅基流动 / OpenAI / Ollama 本地 / 自定义）、顶部启用开关、表单校验、测试连接与保存按钮、底部隐私加密说明。
  - `TopHeader.vue`：在 `📜 历史记录` 右侧添加 `🤖 AI 设置` 按钮（`aiConfig.enabled && aiConfig.isConfigured` 时展示翠绿指示圆点）。
  - `App.vue`：挂载 `<AiSettingsModal />`。

- [ ] **Step 4: 运行前端测试与类型检查确认通过**
  Run: `pnpm test` 与 `pnpm exec vue-tsc --noEmit`
  Expected: PASS（0 类型错误）

- [ ] **Step 5: 提交 Task 5**
  `git add src/types/ipc.ts src/api/tauri.ts src/api/tauri.test.ts src/stores/scanStore.ts src/components/AiSettingsModal.vue src/components/AiSettingsModal.test.ts src/components/TopHeader.vue src/App.vue`
  `git commit -m "feat(ui): add AI settings modal, TopHeader entry and L3 IPC/store integration"`

---

### Task 6：百科卡片 L3 AI 交互、脱敏透明面板与全量回归验证

**Files:**
- Modify: `src/components/WikiCard.vue`
- Modify: `src/components/WikiCard.test.ts`

**Interfaces:**
- Consumes: Task 5 的 `scanStore`（`aiConfig`, `aiAnalyzingNodeId`, `analyzeNodeWithAi`, `openAiSettings`）与 `tauriApi.getNodeSanitizedFeatures`
- Produces: 完整的 `WikiCard.vue` L3 AI 解读交互闭环

- [ ] **Step 1: 扩展 `src/components/WikiCard.test.ts` 编写失败测试**
  保留原有七态权限隔离测试（将原第 7 态未知目录 `source` 明确设为 `"unclassified"`），并新增测试用例 `test_l3_ai_advisor_controls_visibility_privacy_and_isolation`：
  1. `Unknown` (`unclassified`) 目录在 `aiConfig.enabled = true` 时展示 `[data-testid="btn-ai-analyze"]` 与脱敏特征查看按钮；未配置时点击自动拉起 `scan.aiSettingsOpen === true`；
  2. `L2` (`l2PeSignature` / `l2Registry`) 目录同样开放 `[data-testid="btn-ai-analyze"]`，而 `L1Builtin` / `Red` / `VirtualUnaccounted` 不展示 AI 按钮；
  3. 当 `aiConfig.enabled = false` 时，隐藏所有 AI 分析按钮；
  4. 当节点已由 AI 分析为 `safeCache` 并钳制为 `Yellow::ConfirmRecycle`（`source: "l3Ai"`, `aiAdviceLevel: "safeCache"`）时，展示 `"🤖 L3 AI 智能顾问"` 来源徽章、AI 评估提示条、`[🔄 重新分析]` 按钮及 `🟡` 二次确认回收按钮，且**绝不渲染 `[data-testid="btn-add-cart"]`**（纯绿购物车隔离铁律）；
  5. 点击 `[data-testid="btn-ai-features-toggle"]` 触发 `tauriApi.getNodeSanitizedFeatures(nodeId)` 并渲染后端返回的脱敏路径与扩展名摘要。

- [ ] **Step 2: 运行测试验证初始失败**
  Run: `pnpm test src/components/WikiCard.test.ts`
  Expected: FAIL

- [ ] **Step 3: 升级 `src/components/WikiCard.vue`**
  - `sourceLabel` 新增 `case "l3Ai": return "🤖 L3 AI 智能顾问"`。
  - 新增 `canShowAiAdvisor` 计算属性：要求 `scanStore.aiConfig.enabled === true`、`detail.kind === 'directory'`、`source` 属于 `unclassified | l2Registry | l2PeSignature | l3Ai`、且 `riskLevel.kind` 非 `red` / `recycleBin` / `yellow(guideOnly|systemCleanTool)`。
  - 节点切换时（`watch(() => detail.value?.nodeId)`）自动收起脱敏特征预览面板并清空上次拉取的 `sanitizedFeatures` 缓存。
  - 展示 AI 风险评估专属提示条（基于 `detail.semantic.aiAdviceLevel` 渲染对应语义配色与清晰说明）与 `[✨ 让 AI 分析这个文件夹的作用]` / `[🔄 重新分析]` 按钮，保留原有七态操作隔离按钮区不变。

- [ ] **Step 4: 执行全量端到端验证（前端测试 + 类型检查 + 生产构建 + Rust 全量测试）**
  Run:
  - `pnpm test`
  - `pnpm exec vue-tsc --noEmit`
  - `pnpm build`
  - `cargo test --manifest-path src-tauri/Cargo.toml`
  Expected: 全部 100% PASS，无任何编译错误或警告。

- [ ] **Step 5: 提交 Task 6**
  `git add src/components/WikiCard.vue src/components/WikiCard.test.ts`
  `git commit -m "feat(ui): integrate L3 AI directory advisor and sanitized feature viewer in WikiCard"`
