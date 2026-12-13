<div align="center">

<img src="src-tauri/icons/128x128.png" alt="ClearMap Logo" width="84" height="84" />

# 明白清 ClearMap

**让普通人也能「看得懂、敢清理、删不坏」的 Windows 智能磁盘空间可视化分析与安全清理工具**

简体中文 | [English](./README_EN.md)

[![Version](https://img.shields.io/badge/version-v1.5.0-10b981?style=flat-square)](./release)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20x64-0078d6?style=flat-square)](./src-tauri/tauri.conf.json)
[![Stack](https://img.shields.io/badge/stack-Tauri%20v2%20%2B%20Rust%20%2B%20Vue%203-f97316?style=flat-square)](./package.json)
[![Installer](https://img.shields.io/badge/setup-1.29%20MiB-0ea5e9?style=flat-square)](./release)
[![Portable](https://img.shields.io/badge/portable-3.51%20MiB-6366f1?style=flat-square)](./release)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6?style=flat-square)](./LICENSE)

</div>

---

## 📖 项目简介

Windows 用户的 C 盘经常在不知不觉中爆红，但面对 `AppData`、`ProgramData`、`WinSxS` 以及成百上千个缩写晦涩的文件夹，普通用户往往陷入两难：**看不懂不敢删，用流氓清理工具又怕误删聊天记录或搞崩系统。**

**明白清（ClearMap）** 基于 **Tauri v2 + Rust + Vue 3** 构建，彻底摒弃广告弹窗、常驻后台与激进直删逻辑，以极客级的底层工程能力提供普通人一看就懂的清理体验：

- **看得懂**：自研 Canvas 2D 交互式矩形树图 + **L1 规则 / L2 本地探针 / L3 AI 顾问**三层语义识别，把晦涩英文目录翻译成通俗中文「文件百科」与删后影响说明。
- **敢清理**：四色风险分级 + 纯绿购物车隔离 + 一键定位资源管理器 + 微信/QQ 专属迁移图文指引。
- **删不坏**：硬编码系统禁区守卫 + 重解析点防循环 + **100% 系统回收站兜底**（0 永久删除调用）+ 5 MB 滚动 JSONL 审计日志。

---

## ✨ 核心亮点与实测数据

| 维度 | 核心能力与实测表现 |
| :--- | :--- |
| **极致轻量体积** | `v1.5.0` NSIS 安装包仅 **1.29 MiB**，免安装单文件绿色版仅 **3.51 MiB**。全链路复用 Windows 原生 API（`Win32` / `Wdk` / `WinHTTP` / `DPAPI` / `COM`），零 `reqwest` / OpenSSL 依赖膨胀。 |
| **高速精准扫描** | Rust 工作窃取并发扫描（`crossbeam-deque`）+ 原生 `NtQueryDirectoryFile` + 64-bit `FileId` 硬链接并发确定性去重 + OneDrive 云端占位过滤 + 循环联接保护。<br>本机真机 `C:\`（约 **971,399** 个文件 / 220 GB）实测耗时 **41.6 秒**，与系统已用空间误差 **`0.000%`**。 |
| **L1 + L2 离线识别** | 内置 **75 条**精选规则（覆盖 Windows 核心、微信/QQ 精细拆分缓存与聊天数据、主流浏览器及高频国产软件），结合后台注册表 `Uninstall` 索引与 `.exe` PE 签名探测（屏蔽系统/厂商中间容器误判）。真机 `C:\` Top 20 空间占用识别率 **`20/20 (100%)`**。 |
| **L3 AI 智能目录顾问** | `v1.5.0` 新增：支持接入 **DeepSeek、阿里云通义千问、硅基流动、OpenAI、本地 Ollama** 及任意 OpenAI 兼容接口，按需将陌生文件夹解读为中文用途与风险建议；支持一键测试连通性、本地缓存（上限 500 条）防重复耗费 Token。 |
| **真实层级树图交互** | 自研 Canvas 2D Squarified 矩形树图，严格按**真实物理目录层级**展示，支持单击查看百科、双击逐级下钻、面包屑跳转及 `<0.15%` 长尾微块自动折叠；顶部三段式磁盘容量条实时可视化「正常占用 / 回收站 / 可用空间」。 |
| **全链路可逆清理** | 支持「一键全选安全缓存」与底部纯绿购物车批量处理，自动执行回收站配额与 `NukeOnDelete` 前置体检、超额自动分批、独占持锁文件无感跳过，并生成清理战报与审计记录。 |

---

## 🛡️ 五层防误删安全与隐私架构

> [!IMPORTANT]
> ClearMap 将**“绝不误删用户重要数据与系统核心文件”**作为不可逾越的工程红线，所有防护机制均在 Rust 后端强制执行，而非仅靠前端隐藏按钮。

1. **四色风险分级与纯绿购物车隔离**
   - `🟢 安全清理`：明确可再生的缓存/临时文件，**唯一允许**进入「一键全选」与底部批量购物车的级别。
   - `🟡 人工决策`：可能包含个人数据、配置、下载项或应用存档；不进入批量购物车，仅支持打开位置核实、查看迁移指南或在右侧卡片独立二次确认移入回收站。
   - `🔴 系统禁区`：Windows 核心、启动项与关键运行目录；前端物理屏蔽删除操作，后端单向安全锁禁止任何外部规则将红区降级。
   - `⚪ 未知目录`：未命中规则的目录，可由 L2 探针静默补全或由用户按需触发 L3 AI 解读。
2. **防大模型幻觉红线（L3 安全钳制）**
   - 无论大模型返回何种“可安全清理”结论，后端 `apply_l3_safety_clamp` **严禁将节点升级为 `🟢 Green`**，物理隔绝 AI 定级目录进入批量购物车；AI 判定为缓存/残留的真实目录，操作权限最高仅封顶至 `🟡 ConfirmRecycle`（独立二次确认）。
   - 凡命中硬编码禁区、重解析点或含受保护子树的目录，AI 结论绝不解锁任何回收按钮。
3. **硬编码禁区守卫与路径安全校验**
   - 后端 `HardcodedGuard` 硬编码拦截系统盘根目录、Windows 核心目录、路径穿越（`..`）、设备前缀（`\\.\`）及实时重解析点（软链接/联接点），防止符号链接诱导跨区删除。
   - 调用 `explorer.exe /select,"..."` 高亮定位时执行严格转义与命令注入校验。
4. **100% 系统回收站兜底（0 永久删除调用）**
   - 清理核心基于 Windows COM `IFileOperation`（`FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE`），生产代码**不包含任何直接永久删除调用**；删除前自动检测回收站配额与 `NukeOnDelete` 注册表开关，异常时立即中止或拆批保护。
   - 每次清理均写入 `%LOCALAPPDATA%\ClearMap\logs\cleanup_history.jsonl`（单文件 5 MB 自动滚动备份）。
5. **离线优先与零内容上传隐私边界**
   - 前端 WebView2 CSP 强制锁定 `connect-src 'none'`，未配置或未主动点击 AI 分析时保持**完全离线零联网**。
   - L3 AI 仅在用户主动点击单个目录的「AI 智能解读」时由 Rust 原生 `WinHTTP` 发出请求；仅发送脱敏结构特征（`maskedRelPath`、总字节数、文件数、最多 15 个脱敏子目录名、Top 3 扩展名占比、PE 厂商/产品名、未修改天数），**绝不读取或上传任何文件内容、个人文档文件名或真实 Windows 用户名**，且卡片内支持一键展开审查真实发送的脱敏 JSON。
   - API Key 使用 Windows 原生 **DPAPI**（`CryptProtectData`）绑定当前登录用户加密存储，磁盘不落明文，前端仅回显掩码。

---

## 🚀 下载与快速开始

### 系统要求
- **操作系统**：Windows 10 / Windows 11（64 位 x64）
- **运行环境**：Windows 内置 Microsoft Edge WebView2 Runtime（Windows 11 默认自带，Windows 10 若缺失可从微软官网安装）

### 获取发行版

可直接在仓库的 [`release/`](./release) 目录（或 GitHub Releases）获取预编译二进制：

| 版本 | 形态 | 文件名 | 实测体积 | 适用场景 |
| :---: | :--- | :--- | :---: | :--- |
| `v1.5.0` | **NSIS 安装版** | `ClearMap_v1.5.0_x64-setup.exe` | **1.29 MiB** | 常规安装、开始菜单快捷方式 |
| `v1.5.0` | **单文件绿色版** | `ClearMap_v1.5.0_x64_portable.exe` | **3.51 MiB** | 拷入 U 盘即点即用、免安装无残留 |

### 使用流程

1. **启动与权限选择**：双击运行 ClearMap。需要查看受保护的系统目录完整占用时，可点击顶部切换至**管理员完整模式**；若拒绝 UAC 提权，仍可在**普通权限降级模式**下正常扫描与安全清理。
2. **选择盘符或目录扫描**：在顶部下拉框选择 `C:\`、其他本地磁盘或「指定文件夹...」，点击**一键扫描**。
3. **树图浏览与百科决策**：
   - **单击方块**：右侧展示中文「文件百科」卡片（用途说明、删除影响、扩展名分布与可执行操作）。
   - **双击方块**：按真实目录结构逐级下钻，随时通过顶部面包屑返回上级。
   - **微信/QQ 专项**：针对聊天数据目录内置图文迁移指引，避免误删珍贵记录。
4. **安全清理与复盘**：点击「一键全选安全缓存」或逐项勾选 `🟢` 目录加入底部购物车，执行清理后系统会先体检再移入回收站并生成战报；随时可从顶部直达系统回收站还原文件。
5. **（可选）启用 L3 AI 目录顾问**：
   - 点击顶部 `AI 设置`，选择内置预设（DeepSeek / 通义千问 / 硅基流动 / OpenAI / Ollama 本地模型）或自定义 OpenAI 兼容端点，点击「测试连接」并保存。
   - 选中任意 `⚪ 未知目录` 或 `L2` 识别目录，点击卡片内的「AI 智能解读」即可按需获取中文用途解析；分析结果自动缓存本地，下次查看零 Token 消耗。

### 本地数据与配置目录

所有用户配置、扩展规则、AI 缓存与审计日志均收敛在 `%LOCALAPPDATA%\ClearMap\`：

```text
%LOCALAPPDATA%\ClearMap\
├── ai_config.json              # L3 AI 服务配置（API Key 经 Windows DPAPI 加密）
├── ai_cache.json               # L3 AI 目录解读本地缓存（按脱敏路径键存储，上限 500 条）
├── rules_ext.json              # （可选）用户自定义外部 L1 规则扩展（受红区单向安全锁保护）
└── logs\
    ├── cleanup_history.jsonl   # 清理审计日志（JSONL，单文件上限 5 MB）
    └── cleanup_history.jsonl.1 # 自动滚动历史备份
```

---

## 🏗️ 系统架构与工程结构

### 架构总览

```mermaid
flowchart LR
    subgraph Frontend["Vue 3 + TypeScript 前端 (WebView2, CSP connect-src 'none')"]
        UI["TopHeader / WikiCard / CleanupCart / AiSettingsModal"]
        Store["Pinia 状态机 (scanStore / cartStore)"]
        Canvas["自研 Canvas 2D Squarified 矩形树图引擎"]
        UI <--> Store
        Canvas <--> Store
    end

    subgraph IPC["Tauri v2 IPC (18 Commands + Events)"]
        Bridge["强类型命令与进度事件总线"]
    end

    subgraph Backend["Rust 原生核心 (Windows Win32 / Wdk / COM / WinHTTP / DPAPI)"]
        Scanner["并发扫描器<br/>NtQueryDirectoryFile + FileId 去重"]
        Tree["Arena 内存树 + 真实层级视口"]
        Classifier["三层分类引擎<br/>L1 规则 -> L2 PE/注册表 -> L3 WinHTTP AI"]
        Cleaner["安全清理器<br/>HardcodedGuard + 配额体检 + COM IFileOperation"]
        Persist["本地存储<br/>DPAPI 密钥 / ai_cache / 5MB 滚动审计日志"]

        Scanner --> Tree
        Tree <--> Classifier
        Classifier <--> Persist
        Cleaner --> Persist
    end

    Store <--> Bridge
    Bridge <--> Scanner
    Bridge <--> Tree
    Bridge <--> Classifier
    Bridge <--> Cleaner
```

### 目录结构

```text
CleanMap/
├── rules/
│   └── builtin_rules.json          # 75 条内置 L1 语义识别规则（编译期嵌入二进制）
├── src/                            # Vue 3 + TypeScript + Tailwind CSS v4 前端
│   ├── api/tauri.ts                # 18 个 Tauri IPC 命令强类型封装
│   ├── components/                 # 顶部栏、树图视图、七态百科卡、购物车、AI 设置与迁移弹窗
│   ├── core/treemap/               # 自研 Squarified 布局算法与 Canvas 2D 渲染器
│   ├── stores/                     # Pinia 扫描状态机与纯绿购物车隔离状态
│   └── types/ipc.ts                # 前后端统一驼峰契约类型定义
├── src-tauri/                      # Tauri v2 + Rust 后端
│   ├── src/
│   │   ├── scanner/                # Win32 NtQueryDirectoryFile 并发扫描与硬链接去重
│   │   ├── store/                  # Arena 内存树与真实目录层级视口构建
│   │   ├── classifier/             # L1 规则/锚点/指纹、L2 注册表/PE 探针、L3 WinHTTP AI 与 DPAPI 存储
│   │   ├── cleaner/                # 硬编码禁区守卫、回收站配额体检、两阶段 COM 回收器
│   │   ├── audit.rs                # 5 MB 滚动 JSONL 清理审计日志
│   │   ├── privilege.rs            # UAC 提权检测与重启、驱动器三段容量统计
│   │   └── commands.rs             # 18 个 IPC 命令与并发状态协调
│   └── tests/real_c_drive_bench.rs # 真机 C 盘只读扫描精度与性能基准测试
├── docs/                           # 完整工程设计、PRD、交互说明与验收测试文档
└── release/                        # 预编译 NSIS 安装版与单文件绿色版产物
```

### 工程文档索引

- [产品需求文档（PRD）](./docs/智能磁盘空间分析与清理工具_PRD.md)
- [技术架构设计文档](./docs/智能磁盘空间分析与清理工具_技术架构设计文档.md)
- [交互设计说明文档](./docs/智能磁盘空间分析与清理工具_交互设计说明文档.md)
- [L3 AI 智能目录顾问技术设计方案](./docs/superpowers/specs/2026-12-12-l3-ai-advisor-design.md)
- [V1.0 验收测试报告](./docs/V1.0_验收测试报告.md)

---

## 🛠️ 技术栈与本地开发指南

### 核心技术栈

- **前端**：Vue 3.5 · TypeScript 5.7 · Pinia 2.3 · Tailwind CSS v4 · Vite 6 · Vitest
- **桌面框架与后端**：Tauri v2 · Rust (Edition 2021) · `windows` 0.58 · `crossbeam-deque` · `parking_lot` · `serde`

### 开发环境前置要求

1. **Windows 10 / 11 (x64)**
2. **Node.js**（推荐 LTS）与 **pnpm**
3. **Rust Toolchain**（`rustup` + `x86_64-pc-windows-msvc` 工具链）与 **Visual Studio Build Tools**（C++ 桌面开发组件）

### 常用开发、测试与打包命令

```powershell
# 1. 克隆仓库并安装前端依赖
git clone https://github.com/djkfk/CleanMap.git
cd CleanMap
pnpm install

# 2. 启动桌面端热重载开发模式
pnpm tauri dev

# 3. 运行前端单元测试与 TypeScript 类型检查
pnpm test
pnpm exec vue-tsc --noEmit

# 4. 运行 Rust 后端单元测试与安全防护集成测试
cargo test --manifest-path src-tauri/Cargo.toml

# 5. （可选）运行真机 C 盘只读性能与精度基准测试
cargo test --release --manifest-path src-tauri/Cargo.toml --test real_c_drive_bench -- --ignored --nocapture

# 6. 构建 Release 产物（自动启用 LTO + strip + opt-level="s"）
pnpm tauri build
```

---

## 📅 版本演进

- **`v1.5.0`**（2026-12）
  - 新增 **L3 AI 智能目录顾问**：Rust 原生 WinHTTP 接入 6 种 OpenAI 兼容预设（含本地 Ollama）、DPAPI 加密存储 API Key、本地 500 条缓存与脱敏特征明文审查。
  - 新增防大模型幻觉风险钳制（AI 结果最高封顶 `🟡 ConfirmRecycle`，永不进入批量购物车）。
  - 优化 L2 探针屏蔽系统/厂商中间容器误判，加固 L3 JSON 容错解析。
  - 优化树图视口为严格展示真实物理目录层级，避免自动压平导致的层级跳变困惑。
- **`v1.0.0`**（2026-12）
  - 首发纯离线 MVP：Win32 `NtQueryDirectoryFile` 并发扫描与硬链接去重、Arena 内存树、Canvas 2D Squarified 矩形树图、75 条 L1 内置规则 + L2 PE/注册表探针、四色分级与纯绿购物车、COM `IFileOperation` 回收站两阶段清理与 5 MB 滚动审计日志。

---

<a id="license"></a>
## ⚖️ 开源许可协议

本项目采用 **[MIT License](./LICENSE)** 开源发布。

- 您可以自由使用、复制、修改、合并、发布、分发、再许可及销售本软件及其副本，仅需在所有副本或实质性部分中保留版权声明与本许可声明。
- **免责声明**：本软件按“现状（AS IS）”提供，不附带任何明示或暗示的担保。尽管 ClearMap 内置多层防误删守卫与 100% 系统回收站保护，执行磁盘清理操作前仍建议做好重要个人数据的备份。
