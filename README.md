# SMPP Tool

基于 Rust + egui/eframe 的桌面工具，包含服务端升级检测与 SMPP 客户端测试工具（v3.4 完整支持，v5 部分支持）。

## 功能

### 升级检查

- 标题栏展示当前版本；升级源地址与最近一次检查结果持久化到 exe 同目录的 `config.json`
- 从可配置的 JSON URL 拉取升级清单，按 semver 比较，展示版本号、下载链接与更新说明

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

## 升级清单格式

服务端提供一个返回如下 JSON 的 URL 即可（参考 `update.example.json`）：

```json
{
  "version": "0.2.0",
  "url": "https://example.com/download/smpp_tool-0.2.0-setup.exe",
  "notes": "包含若干修复与改进"
}
```

- `version`：最新版本号（semver 格式，与当前版本比较）
- `url`（可选）：新版本下载地址，非空时显示“前往下载”链接
- `notes`（可选）：更新说明

本地测试：在项目目录执行 `python -m http.server 8080`，应用默认升级源即指向
`http://127.0.0.1:8080/update.example.json`。

## 配置持久化

首次检查更新后，exe 同目录生成 `config.json`：

```json
{
  "check_url": "http://127.0.0.1:8080/update.example.json",
  "last_result": { "current": "0.1.0", "latest": "0.2.0", "update_available": true, "url": "...", "notes": "..." }
}
```

升级源地址在界面中编辑，失焦后自动保存。

## 项目结构

```
src/
├── main.rs        # eframe 入口（release 构建隐藏控制台窗口）
├── app.rs         # 主窗口：页签切换、升级检查面板
├── updater.rs     # 升级检测：拉取 JSON、semver 比较（含单元测试）
├── smpp_ui.rs     # SMPP 客户端 GUI 面板
└── smpp/
    ├── codec.rs   # SMPP 编解码：bind/submit/submit_multi/broadcast/query/cancel/replace/data/deliver + TLV（含单元测试）
    └── client.rs  # 会话线程：TCP/TLS 连接、bind、读写分离、心跳保活
```
