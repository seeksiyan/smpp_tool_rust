//! SMPP 客户端 GUI 面板：连接配置、发送短信、接收日志。

use std::sync::mpsc::Receiver;

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::smpp::client::{spawn_session, BindMode, SmppConfig, SmppEvent, SmppHandle};
use crate::smpp::codec::{self, EncodingMode, SmppVersion};

const TONS: &[(u8, &str)] = &[
    (0, "未知"),
    (1, "国际"),
    (2, "国内"),
    (3, "网络专用"),
    (5, "字母数字"),
];
const NPIS: &[(u8, &str)] = &[(0, "未知"), (1, "ISDN/E164"), (8, "国内")];

// ---------- 主题色（浅色，对齐 Melrose Labs 风格）----------
/// 强调色（主按钮/页签选中）
const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x25, 0x63, 0xEB);
/// 错误/断开
const COLOR_ERROR: egui::Color32 = egui::Color32::from_rgb(0xDC, 0x26, 0x26);
/// 成功/接收
const COLOR_OK: egui::Color32 = egui::Color32::from_rgb(0x16, 0xA3, 0x4A);
/// 连接中（警告琥珀）
const COLOR_WARN: egui::Color32 = egui::Color32::from_rgb(0xD9, 0x77, 0x06);
/// 次要信息/说明文字（灰）
const COLOR_MUTED: egui::Color32 = egui::Color32::from_rgb(0x6B, 0x72, 0x80);
/// 主要文字（深灰）
const TEXT_DARK: egui::Color32 = egui::Color32::from_rgb(0x1F, 0x29, 0x37);
/// 未选中命令页签（浅蓝链接）
const COLOR_LINK: egui::Color32 = egui::Color32::from_rgb(0x3B, 0x82, 0xF6);

// 日志控制台（深色底专用配色）
const LOG_BG: egui::Color32 = egui::Color32::from_rgb(0x17, 0x1B, 0x22);
const LOG_ERROR: egui::Color32 = egui::Color32::from_rgb(0xF8, 0x71, 0x71);
const LOG_OK: egui::Color32 = egui::Color32::from_rgb(0x4A, 0xDE, 0x80);
const LOG_SEND: egui::Color32 = egui::Color32::from_rgb(0x93, 0xC5, 0xFD);
const LOG_MUTED: egui::Color32 = egui::Color32::from_rgb(0x9A, 0xA3, 0xB0);

/// 日志条目：文本 + 颜色 + 可复制的 message_id
struct LogEntry {
    text: String,
    color: egui::Color32,
    copy: Option<String>,
}

/// 按日志前缀分级着色（深色底配色）
fn log_color(text: &str) -> egui::Color32 {
    if text.starts_with("[错误]") || text.starts_with("[断开]") {
        LOG_ERROR
    } else if text.starts_with("[发送]") || text.starts_with("[连接]") {
        LOG_SEND
    } else if text.starts_with("[接收]") {
        LOG_OK
    } else {
        LOG_MUTED
    }
}

/// 大区块：深色加粗标题 + 内容
fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(title).strong().size(16.0).color(TEXT_DARK));
    ui.add_space(4.0);
    body(ui);
    ui.add_space(8.0);
}

/// 纵向输入字段：小标签 + 固定宽输入框（caption 为空则省略说明）
fn vfield(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    caption: &str,
    secret: bool,
    text: &mut String,
    dirty: &mut bool,
) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).strong().size(11.0).color(TEXT_DARK));
        let mut edit = egui::TextEdit::singleline(text).desired_width(width);
        if secret {
            edit = edit.password(true);
        }
        let r = ui.add(edit);
        if !caption.is_empty() {
            ui.label(egui::RichText::new(caption).size(10.0).color(COLOR_MUTED));
        }
        if r.lost_focus() {
            *dirty = true;
        }
    });
    ui.add_space(2.0);
}

/// 统计项：加粗数值 + 灰色说明
fn stat(ui: &mut egui::Ui, value: &str, caption: &str) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(value).strong().size(13.0).color(TEXT_DARK));
        ui.label(egui::RichText::new(caption).size(10.0).color(COLOR_MUTED));
    });
}

/// 可持久化字段（不含密码，凭据仅存内存）
#[derive(Serialize, Deserialize, Default)]
pub struct SmppPersist {
    pub host: String,
    pub port: String,
    pub system_id: String,
    pub system_type: String,
    pub src: String,
    pub dst: String,
    pub use_tls: bool,
    pub bind_mode: BindMode,
    #[serde(default)]
    pub version: SmppVersion,
}

/// 命令页签（SubmitSM 走分段群发流程，其余走单命令流程）
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(clippy::enum_variant_names)]
enum CmdSel {
    SubmitSm,
    DataSm,
    QuerySm,
    CancelSm,
    ReplaceSm,
    BroadcastSm,
}

impl CmdSel {
    fn label(&self) -> &'static str {
        match self {
            CmdSel::SubmitSm => "SubmitSM",
            CmdSel::DataSm => "DataSM",
            CmdSel::QuerySm => "QuerySM",
            CmdSel::CancelSm => "CancelSM",
            CmdSel::ReplaceSm => "ReplaceSM",
            CmdSel::BroadcastSm => "BroadcastSM",
        }
    }

    fn all() -> [CmdSel; 6] {
        [
            CmdSel::SubmitSm,
            CmdSel::DataSm,
            CmdSel::QuerySm,
            CmdSel::CancelSm,
            CmdSel::ReplaceSm,
            CmdSel::BroadcastSm,
        ]
    }
}

pub struct SmppUi {
    pub host: String,
    pub port: String,
    pub system_id: String,
    pub password: String,
    pub system_type: String,
    src_ton: u8,
    src_npi: u8,
    pub src: String,
    dst_ton: u8,
    dst_npi: u8,
    pub dst: String,
    pub message: String,
    encoding: EncodingMode,
    req_dlr: bool,
    /// 长短信 UDH 分段引用号（每条消息递增）
    udh_ref: u8,
    bind_mode: BindMode,
    version: SmppVersion,
    use_tls: bool,
    accept_invalid_certs: bool,
    /// 正在建立连接（绑定按钮禁用反馈）
    connecting: bool,
    cmd_sel: CmdSel,
    msg_id: String,
    bound: bool,
    handle: Option<SmppHandle>,
    events: Option<Receiver<SmppEvent>>,
    log: Vec<LogEntry>,
    /// 日志关键字过滤（不持久化）
    log_filter: String,
    dirty: bool,
}

impl SmppUi {
    pub fn new() -> Self {
        SmppUi {
            host: "smscsim.melroselabs.com".to_string(),
            port: "2775".to_string(),
            system_id: String::new(),
            password: String::new(),
            system_type: String::new(),
            src_ton: 5,
            src_npi: 0,
            src: String::new(),
            dst_ton: 1,
            dst_npi: 1,
            dst: String::new(),
            message: String::new(),
            encoding: EncodingMode::Auto,
            req_dlr: true,
            udh_ref: 1,
            bind_mode: BindMode::Trx,
            version: SmppVersion::default(),
            use_tls: false,
            accept_invalid_certs: false,
            connecting: false,
            cmd_sel: CmdSel::SubmitSm,
            msg_id: String::new(),
            bound: false,
            handle: None,
            events: None,
            log: Vec::new(),
            log_filter: String::new(),
            dirty: false,
        }
    }

    pub fn from_persist(p: SmppPersist) -> Self {
        let mut ui = SmppUi::new();
        if !p.host.is_empty() {
            ui.host = p.host;
        }
        if !p.port.is_empty() {
            ui.port = p.port;
        }
        ui.system_id = p.system_id;
        ui.system_type = p.system_type;
        ui.src = p.src;
        ui.dst = p.dst;
        ui.use_tls = p.use_tls;
        ui.bind_mode = p.bind_mode;
        ui.version = p.version;
        ui
    }

    pub fn persist(&self) -> SmppPersist {
        SmppPersist {
            host: self.host.clone(),
            port: self.port.clone(),
            system_id: self.system_id.clone(),
            system_type: self.system_type.clone(),
            src: self.src.clone(),
            dst: self.dst.clone(),
            use_tls: self.use_tls,
            bind_mode: self.bind_mode,
            version: self.version,
        }
    }

    fn push_log(&mut self, line: String) {
        self.log.push(LogEntry { color: log_color(&line), text: line, copy: None });
        if self.log.len() > 500 {
            self.log.drain(..self.log.len() - 500);
        }
    }

    /// 带可复制 message_id 的日志条目
    fn push_log_copy(&mut self, line: String, msg_id: String) {
        self.log.push(LogEntry { color: log_color(&line), text: line, copy: Some(msg_id) });
        if self.log.len() > 500 {
            self.log.drain(..self.log.len() - 500);
        }
    }

    /// 处理会话事件
    fn poll(&mut self) {
        let mut got = Vec::new();
        if let Some(rx) = &self.events {
            while let Ok(ev) = rx.try_recv() {
                got.push(ev);
            }
        }
        for ev in got {
            match ev {
                SmppEvent::Bound => {
                    self.bound = true;
                    self.connecting = false;
                    self.push_log("[状态] 已绑定".into());
                }
                SmppEvent::Disconnected(msg) => {
                    self.bound = false;
                    self.connecting = false;
                    self.handle = None;
                    self.push_log(format!("[断开] {msg}"));
                }
                SmppEvent::SubmitResp { seq, status, message_id } => {
                    if status == 0 {
                        self.push_log_copy(
                            format!("[接收] SubmitSMResp seq={seq} 成功 msg_id={message_id}"),
                            message_id,
                        );
                    } else {
                        self.push_log(format!(
                            "[接收] SubmitSMResp seq={seq} 失败 0x{status:08X} ({})", codec::status_desc(status)
                        ));
                    }
                }
                SmppEvent::SubmitMultiResp { seq, status, message_id, unsuccess } => {
                    if status == 0 {
                        self.push_log(format!(
                            "[接收] SubmitMultiResp seq={seq} 成功 msg_id={message_id} 未成功={} 个",
                            unsuccess.len()
                        ));
                        for (ton, _npi, addr, err) in unsuccess {
                            self.push_log(format!("[未成功] TON={ton} {addr} 错误 0x{err:02X}"));
                        }
                    } else {
                        self.push_log(format!(
                            "[接收] SubmitMultiResp seq={seq} 失败 0x{status:08X} ({})", codec::status_desc(status)
                        ));
                    }
                }
                SmppEvent::Deliver { src, dst, text } => {
                    self.push_log(format!("[接收] DeliverSM {src} -> {dst}: {text}"));
                }
                SmppEvent::QueryResp { seq, status, message_id, state, final_date } => {
                    if status == 0 {
                        self.push_log(format!(
                            "[接收] QuerySMResp seq={seq} id={message_id} 状态={} 完成={final_date}",
                            codec::message_state_text(state)
                        ));
                    } else {
                        self.push_log(format!(
                            "[接收] QuerySMResp seq={seq} 失败 0x{status:08X} ({})", codec::status_desc(status)
                        ));
                    }
                }
                SmppEvent::CancelResp { seq, status, message_id } => {
                    if status == 0 {
                        self.push_log(format!("[接收] CancelSMResp seq={seq} 取消成功 id={message_id}"));
                    } else {
                        self.push_log(format!(
                            "[接收] CancelSMResp seq={seq} 失败 0x{status:08X} ({})", codec::status_desc(status)
                        ));
                    }
                }
                SmppEvent::ReplaceResp { seq, status, message_id } => {
                    if status == 0 {
                        self.push_log(format!("[接收] ReplaceSMResp seq={seq} 替换成功 id={message_id}"));
                    } else {
                        self.push_log(format!(
                            "[接收] ReplaceSMResp seq={seq} 失败 0x{status:08X} ({})", codec::status_desc(status)
                        ));
                    }
                }
                SmppEvent::DataResp { seq, status, message_id } => {
                    if status == 0 {
                        self.push_log_copy(
                            format!("[接收] DataSMResp seq={seq} 成功 msg_id={message_id}"),
                            message_id,
                        );
                    } else {
                        self.push_log(format!(
                            "[接收] DataSMResp seq={seq} 失败 0x{status:08X} ({})", codec::status_desc(status)
                        ));
                    }
                }
                SmppEvent::BroadcastResp { seq, status, message_id } => {
                    if status == 0 {
                        self.push_log_copy(
                            format!("[接收] BroadcastSMResp seq={seq} 成功 broadcast_id={message_id}"),
                            message_id,
                        );
                    } else {
                        self.push_log(format!(
                            "[接收] BroadcastSMResp seq={seq} 失败 0x{status:08X} ({})", codec::status_desc(status)
                        ));
                    }
                }
                SmppEvent::Log(line) => self.push_log(format!("[会话] {line}")),
            }
        }
    }

    /// 顶栏右侧常驻状态摘要：状态胶囊 + host:port + bind 模式
    pub fn header_status(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (bg, text) = if self.bound {
                (COLOR_OK, "Bound")
            } else if self.connecting {
                (COLOR_WARN, "Connecting")
            } else {
                (COLOR_ERROR, "Unbound")
            };
            egui::Frame::default()
                .fill(bg)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(text).strong().size(11.0).color(egui::Color32::WHITE));
                });
            if !self.host.trim().is_empty() {
                ui.monospace(
                    egui::RichText::new(format!("{}:{}", self.host.trim(), self.port.trim()))
                        .color(COLOR_MUTED),
                );
            }
            ui.weak(match self.bind_mode {
                BindMode::Trx => "TRX",
                BindMode::Tx => "TX",
                BindMode::Rx => "RX",
            });
        });
    }

    fn bind(&mut self) {
        if self.bound || self.connecting {
            return;
        }
        let port: u16 = match self.port.trim().parse() {
            Ok(p) => p,
            Err(_) => {
                self.push_log("[错误] 端口格式错误".into());
                return;
            }
        };
        if self.system_id.trim().is_empty() {
            self.push_log("[错误] System ID 不能为空".into());
            return;
        }
        let cfg = SmppConfig {
            host: self.host.trim().to_string(),
            port,
            system_id: self.system_id.trim().to_string(),
            password: self.password.clone(),
            system_type: self.system_type.trim().to_string(),
            use_tls: self.use_tls,
            accept_invalid_certs: self.accept_invalid_certs,
            bind_mode: self.bind_mode,
            version: self.version,
        };
        let (handle, events) = spawn_session(cfg);
        self.handle = Some(handle);
        self.events = Some(events);
        self.connecting = true;
        self.push_log(format!("[连接] 正在连接 {}:{} ...", self.host, port));
    }

    fn submit(&mut self) {
        let handle = match &self.handle {
            Some(h) if self.bound => h.clone(),
            _ => return,
        };
        if self.message.is_empty() {
            self.push_log("[错误] 短信内容为空".into());
            return;
        }
        // 目标地址支持逗号/分号分隔的多地址 -> SubmitMulti
        let dst_field = self.dst.trim().to_string();
        let dests: Vec<(u8, u8, String)> = dst_field
            .split([',', '，', ';', '；'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| (self.dst_ton, self.dst_npi, s.to_string()))
            .collect();
        if dests.is_empty() {
            self.push_log("[错误] 目标地址为空".into());
            return;
        }
        let parts = match codec::build_message_parts(&self.message, self.encoding, self.udh_ref) {
            Ok(p) => p,
            Err(e) => {
                self.push_log(format!("[错误] {e}"));
                return;
            }
        };
        self.udh_ref = self.udh_ref.wrapping_add(1);
        let total = parts.len();
        for (i, part) in parts.iter().enumerate() {
            let seg_note = if total > 1 {
                format!("（第 {}/{} 段）", i + 1, total)
            } else {
                String::new()
            };
            if dests.len() > 1 {
                let seq = handle.submit_multi(codec::SubmitMulti {
                    dests: dests.clone(),
                    esm_class: part.esm_class,
                    registered_delivery: if self.req_dlr { 1 } else { 0 },
                    data_coding: part.data_coding,
                    payload: part.payload.clone(),
                });
                self.push_log(format!(
                    "[发送] SubmitMulti seq={seq} dests={} len={}{}",
                    dests.len(),
                    part.payload.len(),
                    seg_note
                ));
            } else {
                let (dst_ton, dst_npi, dst) = &dests[0];
                let seq = handle.submit(codec::SubmitSm {
                    src_ton: self.src_ton,
                    src_npi: self.src_npi,
                    src: self.src.trim().to_string(),
                    dst_ton: *dst_ton,
                    dst_npi: *dst_npi,
                    dst: dst.clone(),
                    esm_class: part.esm_class,
                    registered_delivery: if self.req_dlr { 1 } else { 0 },
                    data_coding: part.data_coding,
                    payload: part.payload.clone(),
                });
                self.push_log(format!(
                    "[发送] SubmitSM seq={seq} dst={dst} len={}{}",
                    part.payload.len(),
                    seg_note
                ));
            }
        }
    }

    /// 执行其他命令（DataSM/QuerySM/CancelSM/ReplaceSM）
    fn send_other(&mut self) {
        let handle = match &self.handle {
            Some(h) if self.bound => h.clone(),
            _ => return,
        };
        let sel = self.cmd_sel;
        if matches!(sel, CmdSel::QuerySm | CmdSel::CancelSm | CmdSel::ReplaceSm)
            && self.msg_id.trim().is_empty()
        {
            self.push_log("[错误] Message ID 不能为空".into());
            return;
        }
        if sel == CmdSel::ReplaceSm && self.message.is_empty() {
            self.push_log("[错误] 替换内容为空".into());
            return;
        }
        if sel == CmdSel::ReplaceSm && self.message.is_empty() {
            self.push_log("[错误] 替换内容为空".into());
            return;
        }
        if sel == CmdSel::BroadcastSm {
            // BroadcastSM 仅 SMPP v5 存在
            if self.version != SmppVersion::V5 {
                self.push_log("[错误] BroadcastSM 仅 SMPP v5 支持，请先切换版本并以 v5 重新绑定".into());
                return;
            }
            if self.message.is_empty() {
                self.push_log("[错误] 广播内容为空".into());
                return;
            }
        }
        match sel {
            // SubmitSM 走 submit() 分段群发流程，不会进入此处
            CmdSel::SubmitSm => {}
            CmdSel::DataSm => {
                let (data_coding, payload) = match codec::encode_message(&self.message, self.encoding) {
                    Ok(v) => v,
                    Err(e) => {
                        self.push_log(format!("[错误] {e}"));
                        return;
                    }
                };
                handle.data_sm(codec::DataSm {
                    src_ton: self.src_ton,
                    src_npi: self.src_npi,
                    src: self.src.trim().to_string(),
                    dst_ton: self.dst_ton,
                    dst_npi: self.dst_npi,
                    dst: self.dst.trim().to_string(),
                    registered_delivery: if self.req_dlr { 1 } else { 0 },
                    data_coding,
                    payload,
                });
            }
            CmdSel::QuerySm => {
                handle.query_sm(codec::QuerySm {
                    message_id: self.msg_id.trim().to_string(),
                    src_ton: self.src_ton,
                    src_npi: self.src_npi,
                    src: self.src.trim().to_string(),
                });
            }
            CmdSel::CancelSm => {
                handle.cancel_sm(codec::CancelSm {
                    message_id: self.msg_id.trim().to_string(),
                    src: self.src.trim().to_string(),
                });
            }
            CmdSel::ReplaceSm => {
                let (data_coding, payload) = match codec::encode_message(&self.message, self.encoding) {
                    Ok(v) => v,
                    Err(e) => {
                        self.push_log(format!("[错误] {e}"));
                        return;
                    }
                };
                handle.replace_sm(codec::ReplaceSm {
                    message_id: self.msg_id.trim().to_string(),
                    src: self.src.trim().to_string(),
                    registered_delivery: if self.req_dlr { 1 } else { 0 },
                    data_coding,
                    payload,
                });
            }
            CmdSel::BroadcastSm => {
                let (data_coding, payload) = match codec::encode_message(&self.message, self.encoding) {
                    Ok(v) => v,
                    Err(e) => {
                        self.push_log(format!("[错误] {e}"));
                        return;
                    }
                };
                let seq = handle.broadcast_sm(codec::BroadcastSm {
                    src_ton: self.src_ton,
                    src_npi: self.src_npi,
                    src: self.src.trim().to_string(),
                    data_coding,
                    payload,
                });
                self.push_log(format!("[发送] BroadcastSM seq={seq} src={}", self.src.trim()));
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll();

        // 双栏：左 = 会话配置（低频，固定宽），右 = 主工作区（高频，占满剩余）
        ui.horizontal(|ui| {
            // ---- 左栏：会话配置 ----
            // 注意：Frame 内容会继承父级 horizontal 布局，需显式切换为 top_down
            egui::Frame::default()
                .fill(egui::Color32::WHITE)
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        ui.set_min_width(276.0);
                        ui.label(egui::RichText::new("连接").strong().size(14.0).color(TEXT_DARK));
                        ui.add_space(2.0);
                        vfield(ui, 250.0, "Host", "", false, &mut self.host, &mut self.dirty);
                        vfield(ui, 250.0, "Port", "", false, &mut self.port, &mut self.dirty);
                        vfield(ui, 250.0, "System ID", "", false, &mut self.system_id, &mut self.dirty);
                        vfield(ui, 250.0, "Password", "仅存内存，不落盘", true, &mut self.password, &mut self.dirty);
                        vfield(ui, 250.0, "System Type", "", false, &mut self.system_type, &mut self.dirty);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("Version").strong().size(11.0).color(TEXT_DARK));
                            egui::ComboBox::from_id_salt("smpp_version")
                                .selected_text(match self.version {
                                    SmppVersion::V34 => "v3.4 (0x34)",
                                    SmppVersion::V5 => "v5 (0x50)",
                                })
                                .show_ui(ui, |ui| {
                                    if ui.selectable_value(&mut self.version, SmppVersion::V34, "v3.4 (0x34)").clicked()
                                        || ui.selectable_value(&mut self.version, SmppVersion::V5, "v5 (0x50)").clicked()
                                    {
                                        self.dirty = true;
                                    }
                                });
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut self.use_tls, "TLS").changed() {
                                self.dirty = true;
                            }
                            if self.use_tls && ui.checkbox(&mut self.accept_invalid_certs, "忽略证书").changed() {
                                self.dirty = true;
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("+ TRX").clicked() {
                                self.bind_mode = BindMode::Trx;
                                self.bind();
                            }
                            if ui.button("+ TX").clicked() {
                                self.bind_mode = BindMode::Tx;
                                self.bind();
                            }
                            if ui.button("+ RX").clicked() {
                                self.bind_mode = BindMode::Rx;
                                self.bind();
                            }
                        });
                        ui.add_space(2.0);
                        if ui
                            .add_enabled(
                                self.bound,
                                egui::Button::new("Unbind").min_size(egui::vec2(250.0, 28.0)),
                            )
                            .clicked()
                            && let Some(h) = &self.handle
                        {
                            h.unbind();
                        }
                    });
                });

            // ---- 右栏：主工作区 ----
            ui.vertical(|ui| {
                // 限制内容宽度，避免右缘被窗口裁切
                ui.set_max_width((ui.available_width() - 8.0).max(300.0));

        section(ui, "Commands", |ui| {
            // 命令页签（链接样式，选中高亮）
            ui.horizontal(|ui| {
                for c in CmdSel::all() {
                    let selected = self.cmd_sel == c;
                    let mut text =
                        egui::RichText::new(c.label()).color(if selected { ACCENT } else { COLOR_LINK });
                    if selected {
                        text = text.strong().underline();
                    }
                    if ui.add(egui::Label::new(text).sense(egui::Sense::click())).clicked() {
                        self.cmd_sel = c;
                    }
                    ui.add_space(6.0);
                }
            });
            ui.add_space(4.0);

            let sel = self.cmd_sel;
            // 源地址行（所有命令共用）
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("源地址").strong().size(12.0).color(TEXT_DARK));
                let e = ui.add(egui::TextEdit::singleline(&mut self.src).desired_width(160.0));
                combo(ui, "src_ton", "TON", &mut self.src_ton, TONS);
                combo(ui, "src_npi", "NPI", &mut self.src_npi, NPIS);
                if e.lost_focus() {
                    self.dirty = true;
                }
            });
            // 目标地址行（SubmitSM/DataSM）
            if matches!(sel, CmdSel::SubmitSm | CmdSel::DataSm) {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("目标地址").strong().size(12.0).color(TEXT_DARK));
                    let e = ui.add(egui::TextEdit::singleline(&mut self.dst).desired_width(160.0));
                    combo(ui, "dst_ton", "TON", &mut self.dst_ton, TONS);
                    combo(ui, "dst_npi", "NPI", &mut self.dst_npi, NPIS);
                    if e.lost_focus() {
                        self.dirty = true;
                    }
                });
            }
            // Message ID 行（Query/Cancel/Replace）
            if matches!(sel, CmdSel::QuerySm | CmdSel::CancelSm | CmdSel::ReplaceSm) {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Message ID").strong().size(12.0).color(TEXT_DARK));
                    ui.add(egui::TextEdit::singleline(&mut self.msg_id).desired_width(200.0));
                });
            }
            // 内容相关行（编码/回执/内容+示例）
            if matches!(
                sel,
                CmdSel::SubmitSm | CmdSel::DataSm | CmdSel::ReplaceSm | CmdSel::BroadcastSm
            ) {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("编码").strong().size(12.0).color(TEXT_DARK));
                    egui::ComboBox::from_id_salt("encoding")
                        .selected_text(match self.encoding {
                            EncodingMode::Auto => "自动 (GSM-7/UCS-2)",
                            EncodingMode::Ascii => "ASCII",
                            EncodingMode::Gsm7 => "GSM-7",
                            EncodingMode::Ucs2 => "UCS-2",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.encoding, EncodingMode::Auto, "自动 (GSM-7/UCS-2)");
                            ui.selectable_value(&mut self.encoding, EncodingMode::Ascii, "ASCII");
                            ui.selectable_value(&mut self.encoding, EncodingMode::Gsm7, "GSM-7");
                            ui.selectable_value(&mut self.encoding, EncodingMode::Ucs2, "UCS-2");
                        });
                    ui.label("回执:");
                    egui::ComboBox::from_id_salt("dlr")
                        .selected_text(if self.req_dlr { "MC 回执" } else { "无" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.req_dlr, true, "MC 回执");
                            ui.selectable_value(&mut self.req_dlr, false, "无");
                        });
                });
                // Message 输入 + 示例内容按钮列
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.message)
                            .hint_text("短信内容...")
                            .desired_rows(6)
                            .desired_width(ui.available_width() - 230.0),
                    );
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("示例内容").strong().size(12.0).color(TEXT_DARK));
                        ui.horizontal(|ui| {
                            if ui.add_sized([112.0, 22.0], egui::Button::new("GSM, 1 段")).clicked() {
                                self.message = "Hello, world! This is a GSM-7 single part SMS.".into();
                            }
                            if ui.add_sized([112.0, 22.0], egui::Button::new("UCS2, 1 段")).clicked() {
                                self.message = "你好，世界！这是一条 UCS-2 单段测试短信。".into();
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.add_sized([112.0, 22.0], egui::Button::new("GSM, 3 段")).clicked() {
                                self.message = format!("{}END", "abc123 ".repeat(50));
                            }
                            if ui.add_sized([112.0, 22.0], egui::Button::new("UCS2, 3 段")).clicked() {
                                self.message = "中文测试短信，".repeat(28);
                            }
                        });
                        if ui.add_sized([228.0, 20.0], egui::Button::new("清空")).clicked() {
                            self.message.clear();
                        }
                    });
                });
            }

            // BroadcastSM 仅 v5 提示
            if sel == CmdSel::BroadcastSm && self.version != SmppVersion::V5 {
                ui.label(egui::RichText::new(
                    "BroadcastSM 仅 SMPP v5 支持，请先切换版本并以 v5 重新绑定",
                )
                .color(COLOR_WARN));
            }

            // 底部：SubmitSM 实时统计 + 大按钮；其余命令右对齐执行按钮
            ui.horizontal(|ui| {
                if sel == CmdSel::SubmitSm {
                    match codec::build_message_parts(&self.message, self.encoding, self.udh_ref) {
                        Ok(parts) if !parts.is_empty() => {
                            let bits: usize = parts.iter().map(|p| p.payload.len() * 8).sum();
                            let charset = match parts[0].data_coding {
                                0 => "GSM7",
                                8 => "UCS2",
                                _ => "ASCII",
                            };
                            stat(ui, &format!("{} SMS", parts.len()), "每条短信分段数");
                            stat(
                                ui,
                                &format!("{} 字符 ({} bits)", self.message.chars().count(), bits),
                                "消息大小",
                            );
                            stat(ui, charset, "建议字符集");
                        }
                        Ok(_) => {}
                        Err(e) => {
                            ui.label(egui::RichText::new(e).color(COLOR_ERROR));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(
                            egui::RichText::new("Submit").strong().size(14.0).color(egui::Color32::WHITE),
                        )
                        .fill(ACCENT)
                        .min_size(egui::vec2(170.0, 34.0));
                        if ui.add_enabled(self.bound, btn).clicked() {
                            self.submit();
                        }
                    });
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(egui::RichText::new("执行").strong()).fill(ACCENT);
                        if ui.add_enabled(self.bound, btn).clicked() {
                            self.send_other();
                        }
                    });
                }
            });
        });

        section(ui, "Log", |ui| {
            // 过滤 + 清空
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.log_filter)
                        .desired_width(220.0)
                        .hint_text("过滤关键字..."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("清空日志").clicked() {
                        self.log.clear();
                    }
                });
            });
            // 控制台：深色底 + 彩色等宽文字，占满剩余高度
            egui::Frame::default()
                .fill(LOG_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        // 纵向布局中 available_height 是扣除上方内容后的剩余高度，
                        // 限制在 140-260 之间：剩余够就占满，不够时保底
                        .max_height(ui.available_height().clamp(140.0, 260.0))
                        .show(ui, |ui| {
                            let filter = self.log_filter.trim().to_lowercase();
                            for entry in &self.log {
                                if !filter.is_empty() && !entry.text.to_lowercase().contains(&filter) {
                                    continue;
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.monospace(
                                        egui::RichText::new(&entry.text).color(entry.color).size(12.0),
                                    );
                                    if let Some(id) = &entry.copy
                                        && ui.small_button("复制").clicked()
                                    {
                                        ui.ctx().copy_text(id.clone());
                                    }
                                });
                            }
                        });
                });
        });
            }); // 右栏
        }); // 双栏
    }

    /// 标记配置有改动待保存（由 app 层读取并落盘）
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

fn combo(ui: &mut egui::Ui, salt: &str, label: &str, value: &mut u8, options: &[(u8, &str)]) {
    let text = options
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, n)| *n)
        .unwrap_or("?");
    egui::ComboBox::from_id_salt(salt)
        .selected_text(format!("{label}: {text}"))
        .width(88.0)
        .show_ui(ui, |ui| {
            for (v, name) in options {
                ui.selectable_value(value, *v, *name);
            }
        });
}
