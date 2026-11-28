# SMPP Tool

基于 Rust + egui/eframe 的桌面工具，包含服务端升级检测与 SMPP 客户端测试工具（v3.4 完整支持，v5 部分支持）。

## 功能

### 升级检查

- 版本号显示在系统标题栏（取自 `Cargo.toml` 的 `CARGO_PKG_VERSION`）；最近一次检查结果持久化到 exe 同目录的 `config.json`
- 检查更新读取内置仓库（`vonjia/smpp_tool_rust`）的 GitHub Releases 最新版本，按 semver 与当前版本比较，展示版本号、Release 页面链接与更新说明

### SMPP 客户端（v3.4 / v5）

- **绑定**：TRX 收发 / TX 仅发送 / RX 仅接收三种 bind 模式，支持 TLS（可忽略证书校验）；协议版本可选 v3.4 或 v5（影响 bind PDU 的 interface_version 字段）
- **发送**：SubmitSM / SubmitMulti（目标地址用逗号或分号分隔即群发）；编码支持自动 / ASCII / GSM-7 / UCS-2；GSM-7 按 GSM 03.38 打包（含扩展字符表），超长短信自动分段（UDH 8-bit 引用号，GSM-7 每段 153 字符、UCS-2 每段 67 字符）
- **其他命令**：DataSM、QuerySM（显示 message_state 状态）、CancelSM、ReplaceSM、BroadcastSM（仅 v5，以源地址作广播区域，内容走 broadcast_content_type TLV）；SubmitMultiResp 展示未成功地址与错误码
- **接收**：DeliverSM 自动回 Resp 并在日志显示（含 UCS-2 解码）；SubmitSMResp/SubmitMultiResp 显示 message_id
- **界面**：浅色主题（参考 Melrose Labs SMPP Client 布局）：顶部连接字段带说明文字 + bind 按钮组 + 状态灯；Commands 命令页签（SubmitSM/DataSM/QuerySM/CancelSM/ReplaceSM/BroadcastSM）+ 示例内容一键填充 + 实时分段统计栏；日志按级别着色（错误红/发送蓝/接收绿），message_id 可一键复制
- **保活**：空闲 15s 发送 EnquireLink，60s 无响应判定断线；连接配置持久化（密码不落盘）

## 构建与运行

需要 Rust 1.85+（stable）：

```powershell
cargo build --release   # 构建发布版
cargo run               # 直接运行
cargo test              # 运行单元测试
```

## 发布新版本

发版源是 GitHub Releases：程序调用 `GET https://api.github.com/repos/vonjia/smpp_tool_rust/releases/latest`，取 `tag_name` 与当前版本比较。所以发版 = **改版本号 → 打 tag → 创建 Release 并上传 exe**。

### 前置准备（一次性）

```powershell
winget install --id GitHub.cli -e   # 安装 GitHub CLI
gh auth login                       # GitHub.com → HTTPS → Login with a web browser
gh auth status                      # 确认账号，scopes 需包含 repo
```

### 发版步骤

以 `v0.2.3` 为例：

```powershell
# 1. 改版本号（界面标题栏、检查更新比较都以它为准）
#    Cargo.toml: version = "0.2.3"
cargo build --release
cargo test

# 2. 生成发布产物（命名固定为 smpp_tool-vX.Y.Z-windows-x64.exe）
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\smpp_tool.exe dist\smpp_tool-v0.2.3-windows-x64.exe

# 3. 提交并打标签
git add Cargo.toml Cargo.lock
git commit -m "chore(release): 发布 v0.2.3"
git tag -a v0.2.3 -m "v0.2.3"
git push origin master
git push origin v0.2.3

# 4. 创建 Release 并上传 exe（说明可用 --notes-file 指定，或 --generate-notes 自动生成）
gh release create v0.2.3 "dist\smpp_tool-v0.2.3-windows-x64.exe" `
  --repo vonjia/smpp_tool_rust --title "v0.2.3" --notes-file notes.md

# 5. 校验 latest 已指向新版本
gh api repos/vonjia/smpp_tool_rust/releases/latest --jq .tag_name
```

### 约定与注意事项

- tag 必须是 semver，可带 `v` 前缀（`v0.2.3` 或 `0.2.3`），否则程序内解析失败会提示格式错误
- 不要发布为 draft 或 pre-release：`releases/latest` 会跳过预发布版本
- 仓库必须保持公开：私有仓库的 API 对匿名请求一律返回 404，程序内检查更新会提示“仓库或 Release 不存在”
- Release 说明建议包含「变更」与「升级方式」两节，与历史版本保持一致
- 发布后旧版本客户端点「帮助 → 检查更新」即可看到新版本号与下载链接
- Release 是 tag 之上的一层记录：只推 tag 不建 Release，`releases/latest` 仍取不到该版本

## 配置持久化

exe 同目录的 `config.json`，保存最近一次检查结果与 SMPP 连接配置（密码与仓库地址不落盘）：

```json
{
  "last_result": {
    "current": "0.2.1",
    "latest": "0.2.2",
    "update_available": true,
    "url": "https://github.com/vonjia/smpp_tool_rust/releases/tag/v0.2.2",
    "notes": "..."
  },
  "smpp": {
    "host": "127.0.0.1",
    "port": "2775",
    "system_id": "test",
    "system_type": "",
    "src": "10086",
    "dst": "10010",
    "use_tls": false,
    "bind_mode": "Trx",
    "version": "V34"
  }
}
```

`bind_mode` 取 `Trx` / `Tx` / `Rx`，`version` 取 `V34` / `V5`；旧配置中已废弃的字段会被自动忽略。

## 项目结构

```
src/
├── main.rs        # eframe 入口（release 构建隐藏控制台窗口）
├── app.rs         # 主窗口：页签切换、检查更新与关于弹窗
├── updater.rs     # 版本检测：读取 GitHub Releases 最新 tag、semver 比较（含单元测试）
├── smpp_ui.rs     # SMPP 客户端 GUI 面板
└── smpp/
    ├── codec.rs   # SMPP 编解码：bind/submit/submit_multi/broadcast/query/cancel/replace/data/deliver + TLV（含单元测试）
    └── client.rs  # 会话线程：TCP/TLS 连接、bind、读写分离、心跳保活
```
