# Phase 6 任务拆解

> 状态：拆解完成，待评审
> 日期：2026-10-24
> 来源：`PROMPT_TEMPLATE.md` 路线图 Phase 6
> 目标读者：实现 Phase 6 的协作者 / AI；建议按“里程碑”分批实现、逐批验证。

---

## 1. Phase 6 目标与验收（原始定义）

**内容**（摘自 `PROMPT_TEMPLATE.md` 路线图）：
- SFTP 远程文件树（文件管理面板接真实数据）
- SSH 密钥管理面板（上下两块）：
  - 上块 = 密钥列表：生成 ed25519/RSA、导入、删除（提示绑定主机数）、行内显示算法徽标 + 指纹 + 绑定计数、⬆ 一键推送公钥到 `authorized_keys`
  - 下块 = 凭据对库「用户名 + 密码」，WindTerm OneKey 模式：新建主机时选用、连接时未配置认证则自动提示选择；**落盘加密存储**
- 资源监控面板（通过 SSH remote 执行 `top`/`vmstat`）
- 新建主机弹窗认证方式改为「凭据对 / 密钥」引用（替换 Phase 1 占位的明文密码字段）

**新增依赖（路线图标注）**：无（russh 已在 Phase 5）。
> ⚠️ 见 §4 开放问题：SFTP 高层库与加密存储很可能需要新增 crate，与“无新增依赖”冲突，需先拍板。

**验收标准**：
1. 文件树能浏览远程目录
2. 生成密钥 → 推送 → 密钥登录成功
3. 新建凭据对 → 主机引用 → 连接自动填充
4. CPU/MEM/DISK/NET 曲线（资源监控绑定当前活动**具体会话**；群发会话下隐藏；无具体会话时图标禁用）

---

## 2. 现状基线（已确认）

| 方面 | 现状 | 影响 |
|---|---|---|
| 面板框架 | `frontend/src/stores/panelStore.ts` 已定义 8 面板，含 `file-tree`(文件管理/左)、`ssh-keys`(SSH密钥/左)、`resource-monitor`(资源监控/右)，均 `active:false` 占位 | Phase6 是给这三个面板接真实数据，布局无需重做 |
| SSH | `src/session/ssh.rs`：russh 0.62 仅**密码**登录；`SshHandler::check_server_key` 直接 `Ok(true)`（注释：Phase6 补主机密钥钉固） | 需扩展密钥认证 + known_hosts |
| 会话抽象 | 交互式 SSH 仅封装了单个 session channel；`SessionHandle` 未暴露底层 russh `Handle` | SFTP / 资源监控需要**额外 channel**（exec/sftp），需扩展句柄暴露 |
| 密钥/凭据 | `src/` 无任何密钥、凭据、加密模块 | 全部新建 |
| 落盘/加密 | `src/` 无 config/secret 落盘模块；前端 `quickCommandStore` 仍内存态（注释“Phase4+ 随 config.json 持久化”） | “凭据/密钥落盘加密存储”缺前置机制，需先建安全存储 |
| 依赖 | `Cargo.toml`：tauri/serde/tokio/alacritty_terminal/portable-pty/**russh 0.62.4(ring)**；无 `russh-sftp`、无 `aes-gcm`/`argon2`/`keyring` | SFTP 与加密很可能要新增 crate（见 §4） |
| 新建主机 | `NewHostDialog.vue` 用**明文 password** 字段（Phase1 占位） | 需改为凭据对/密钥引用 |

---

## 3. 里程碑与任务拆解

> 顺序原则：先打“安全存储 + SSH 认证扩展”地基（M0/M1），再建上层（凭据 M2、密钥 M3、主机引用 M4），最后做重活 SFTP(M5) 与资源监控(M6)。每批可独立 `cargo check` / `npm run build` 验证。

### M0 — 安全落盘与加密存储（前置地基）
- **目标**：提供一个 Rust 端“机密存储”能力：加密读写 JSON（密钥/凭据/known_hosts 都用它）。
- **要点**：
  - 设计加密方案（见 §4 加密选型）：主密钥来源 + AES-256-GCM 加密 + 防篡改（nonce/ tag）。
  - 存储位置：Tauri `app_config_dir`/`app_data_dir` 下 `secrets.json`（密文）。
  - 抽象 API：`secret_store::get/set/remove/list`（按 namespace 隔离：`credentials` / `keys-meta` / `known_hosts`）。
  - **私钥本体**建议单独加密存放（或引用用户指定路径），元数据（算法/指纹/绑定主机）放可读索引。
- **涉及**：新增 `src/secrets/`（或 `src/config/`）；`main.rs` 注册 State + commands；Cargo 依赖按 §4 裁决。
- **验收**：写入→读出一致；关闭重开仍在；文件为密文；错误密钥/篡改能识别并安全失败。
- **依赖**：无（最先做）。**风险**：加密选型未定会阻塞 M2/M3。

### M1 — SSH 认证扩展与主机密钥钉固
- **目标**：SSH 支持密钥登录；`check_server_key` 改为 known_hosts 校验（首次确认）。
- **要点**：
  - `SshConnectParams` 扩展认证：`AuthMethod::{Password, PublicKey{ key_ref, passphrase? }}`；保留兼容。
  - russh `authenticate_publickey` 接入；私钥从 M0 存储或用户路径加载（`russh::keys` 解析 ed25519/RSA，支持加密私钥 passphrase）。
  - known_hosts：存 `host:port → 公钥指纹`；`check_server_key` 命中则通过，未命中返回“未知主机”事件，前端弹确认后写入并重连。
- **涉及**：`src/session/ssh.rs`、`src/secrets/`(known_hosts)、`src/session/mod.rs`(create_ssh_session 入参)、前端 `TerminalCanvas`/连接入口（处理 unknown-host 事件）。
- **验收**：密钥登录成功；未知主机有确认流程；已知主机不再提示。
- **依赖**：M0（known_hosts 存储）。与 M5/M6 共享“底层 handle 暴露”。

### M1b — 暴露底层 SSH Handle 以支持多 Channel（架构扩展）
- **目标**：让 SFTP/资源监控能在**同一连接**上开额外 channel，而不新开连接。
- **要点**：`SessionHandle`/`SessionRegistry` 暴露底层 russh `Handle`（按 session_id/host 取）；设计 channel 生命周期与并发安全（Mutex/Arc）。
- **涉及**：`src/session/ssh.rs`、`src/session/mod.rs`(SessionHandle/registry)。
- **验收**：能在交互式会话连接上打开 exec/sftp channel 并收发。
- **依赖**：与 M1 同批或紧随。**风险**：改动核心抽象，需回归本地/SSH 终端不回归。

### M2 — 凭据对库（下块）
- **目标**：「用户名 + 密码」凭据的增删改查 + 加密落盘 + 前端下块 UI。
- **要点**：
  - Rust：`credentials` CRUD commands；经 M0 加密存储；列表返回**脱敏**（不回传明文密码，仅是否存在）。
  - 前端：SSH 密钥面板下块（凭据对列表、新建/编辑/删除、搜索）。
- **涉及**：`src/secrets/`(credentials)、`src/session/mod.rs`(commands)、`SshKeysPanel.vue`(新建，见 M3 面板)。
- **验收**：新建/删除后重开仍在；前端列表不显示明文；可被主机引用（见 M4）。
- **依赖**：M0。

### M3 — SSH 密钥管理面板（上块）
- **目标**：`ssh-keys` 面板上块接真实数据。
- **要点**：
  - 密钥元数据索引（经 M0 存储）：算法(ed25519/RSA)、指纹、备注、绑定主机计数、私钥引用/密文。
  - 生成 ed25519/RSA（`russh::keys` 生成，私钥加密入库）；导入（粘贴/选文件 + 可选 passphrase）；删除（绑定主机数 >0 时提示）。
  - 行内展示：算法徽标 + 指纹(截断) + 绑定计数；⬆ 推送公钥到远端 `authorized_keys`（复用 M1b 的 SSH handle 开 session/exec，`cat >> ~/.ssh/authorized_keys`，注意权限/目录创建）。
- **涉及**：新建 `frontend/src/components/SshKeysPanel.vue`（上下两块容器）+ store；Rust `key_manager` commands。
- **验收**：生成→列表显示算法/指纹/计数；推送后用该密钥登录成功（联动 M1）；删除有绑定提示。
- **依赖**：M0、M1、M1b、M2（同面板容器）。

### M4 — 新建主机弹窗认证改造（凭据对/密钥引用）
- **目标**：`NewHostDialog.vue` 用「凭据对 / 密钥」引用替换明文 password。
- **要点**：
  - 认证方式二选一：引用某凭据对（用户名+密码）或 引用某密钥（+可选 passphrase）。
  - 连接时未配置认证 → 自动弹“选择凭据对/密钥”（OneKey 模式）；选中后**本次连接**使用。
  - 兼容：已有明文 password 的旧主机 → 迁移或提示改为引用（数据迁移策略见 §4）。
  - 前端连接入口（`sessionStore.openHostNewTab`/`create_ssh_session` 入参）改为传认证引用而非明文。
- **涉及**：`NewHostDialog.vue`、`sessionStore.ts`、`paneStore.ts`(连接参数)、`src/session/mod.rs`(create_ssh_session)。
- **验收**：新建主机选凭据对/密钥→连接自动填充成功；未配置时弹选择；验收标准 3 达成。
- **依赖**：M1、M2、M3。

### M5 — SFTP 远程文件树（文件管理面板）
- **目标**：`file-tree` 面板浏览远程目录（及基础上传/下载/删改）。
- **要点**：
  - SFTP 传输层：优先 `russh-sftp`（与 russh 0.62 兼容版本）；若坚持“无新增依赖”则评估手写 SFTP 协议（工作量大，不建议首版）。
  - 复用 M1b 的 SSH handle 开 `sftp` subsystem channel；按“当前活动具体会话”绑定连接。
  - 前端：目录树懒加载、面包屑、双击下载/进入；上传/删除/重命名/新建目录（可分期：先浏览，再传输）。
  - 大文件/二进制：分块 + 进度；路径规范化与错误处理。
- **涉及**：新增 `src/sftp/`；`SessionHandle`(M1b)；新建 `frontend/src/components/FileTreePanel.vue` + store。
- **验收**：验收标准 1（浏览远程目录）；（进阶）上传/下载/删除可用。
- **依赖**：M1b；SFTP 库选型（§4）。**风险**：新增依赖 + 二进制传输正确性。

### M6 — 资源监控面板
- **目标**：`resource-monitor` 面板展示 CPU/MEM/DISK/NET 曲线。
- **要点**：
  - 复用 M1b 的 SSH handle 开 **exec channel** 周期执行 `top -bn1`/`vmstat`/`df`/`/proc/net/dev`（或 `cat /proc/...`），解析为指标。
  - 前端曲线（Canvas/SVG 折线，环形缓冲采样）；刷新间隔可配。
  - 绑定规则：仅当前活动**具体会话**；群发会话下隐藏；无具体会话时图标禁用（`panelStore`/ActivityBar 已有 `isResourceDisabled` 雏形，接真实判定）。
  - 跨平台：Linux 用 `/proc`+`top`；macOS 用 `vm_stat`/`top -l`；Windows 侧降级/提示（SSH 到 *nix 为主）。
- **涉及**：新增 `src/monitor/`；`resource-monitor` 面板前端 `ResourceMonitorPanel.vue` + store。
- **验收**：验收标准 4（四条曲线 + 绑定/禁用规则正确）。
- **依赖**：M1b。**风险**：不同系统命令输出解析差异。

---

## 4. 开放问题（需先拍板，否则会返工）

1. **依赖裁决（最关键）**：路线图标“无新增依赖”，但
   - SFTP：是否引入 `russh-sftp`（推荐，省大量协议工作）？
   - 加密：`aes-gcm` + `argon2`（主密码派生）或 `keyring`（OS 凭据管理器存主密钥）？
   - 若严格零新增依赖，SFTP 需手写协议、加密需复用 `ring`（russh 传递依赖，直接使用需显式声明）——成本高。
   - **建议**：按 `PROMPT_TEMPLATE` 规则在 Phase6 启动时明确增补“新增依赖”清单（`russh-sftp` + 加密二选一）。
2. **加密方案**：主密钥来自 OS keyring（体验好，绑定系统账户）还是用户主密码（跨机器可迁移，需记牢）？
3. **旧主机迁移**：现有明文 `password` 主机，是自动转为“本地凭据对”还是保留明文兼容一段时间？
4. **SFTP 连接模型**：文件树是否只对“当前活动具体会话”可用（与该会话 SSH 连接复用），还是允许独立新建 SFTP 连接？
5. **私钥存放**：私钥密文入库 vs 仅存路径引用（用户自管文件）？

---

## 5. 执行顺序建议（里程碑视图）

```
M0 安全存储  ─┬─> M1 SSH 密钥认证 + known_hosts ─┬─> M2 凭据对库 ─┐
              │                                    │                ├─> M3 密钥面板(上/下块) ─> M4 主机认证改造
              └─> M1b 暴露底层 SSH handle(多 channel) ──────────────┴─> M5 SFTP 文件树
                                                                  └─> M6 资源监控
```
- 可并行：M1 与 M1b 可同批；M2 依赖 M0；M5/M6 依赖 M1b。
- 建议提交节奏：M0+M1+M1b → M2+M3 → M4 → M5 → M6，每批独立验证后再推进。

---

## 6. 涉及/新增文件清单（预排）

**Rust**
- 新增：`src/secrets/`（或 `src/config/`，M0 加密存储 + namespaces）
- 新增：`src/key_manager.rs`（M3 密钥元数据/生成/导入/推送）
- 新增：`src/sftp/`（M5）
- 新增：`src/monitor/`（M6）
- 改动：`src/session/ssh.rs`（M1 密钥认证/known_hosts、M1b handle 暴露）
- 改动：`src/session/mod.rs`（create_ssh_session 入参、commands 注册、SessionHandle）
- 改动：`src/main.rs`（新 State + `generate_handler` 注册）
- 改动：`Cargo.toml`（§4 依赖裁决后）

**前端**
- 新增：`frontend/src/components/SshKeysPanel.vue`（M3，上下两块容器）
- 新增：`frontend/src/components/FileTreePanel.vue`（M5）
- 新增：`frontend/src/components/ResourceMonitorPanel.vue`（M6）
- 新增/改动：对应 `stores/*`（credentials / keys / fileTree / monitor）
- 改动：`frontend/src/components/NewHostDialog.vue`（M4 认证引用）
- 改动：`frontend/src/stores/sessionStore.ts` / `paneStore.ts`（连接参数传认证引用、资源监控禁用判定接真实）
- 改动：`frontend/src/components/SidePanel.vue` / `ActivityBar.vue`（接入三个面板组件与禁用态）

---

## 7. 风险

- **依赖/构建**：`russh-sftp` 版本与 russh 0.62 对齐；加密 crate 选型影响构建与体积（release 有 `lto`/`strip`/`panic=abort`）。
- **核心抽象回归**：M1b 改 `SessionHandle` 可能影响本地/SSH 终端主路径，需回归。
- **安全**：私钥/密码处理（日志禁打印、内存尽量即用即清）、known_hosts 首次确认 UX。
- **跨平台解析**：资源监控 `top/vmstat//proc` 输出格式差异。
- **范围蔓延**：SFTP/资源监控易膨胀，建议先满足“验收标准”最小闭环，再做增强。
