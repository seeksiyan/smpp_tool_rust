//! SMPP 客户端 GUI 面板：连接配置、发送短信、接收日志。

use std::sync::mpsc::Receiver;

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::smpp::client::{spawn_session, BindMode, SmppConfig, SmppEvent, SmppHandle};
use crate::smpp::codec::{self, EncodingMode, SmppVersion};
use crate::theme::{self, BtnKind};

const TONS: &[(u8, &str)] = &[
    (0, "未知"),
    (1, "国际"),
    (2, "国内"),
    (3, "网络专用"),
    (5, "字母数字"),
];
const NPIS: &[(u8, &str)] = &[(0, "未知"), (1, "ISDN/E164"), (8, "国内")];

/// 日志条目：文本 + 颜色 + 可复制的 message_id
struct LogEntry {
    text: String,
    color: egui::Color32,
    copy: Option<String>,
}

/// 按日志前缀分级着色（深色底配色）
fn log_color(text: &str) -> egui::Color32 {
    if text.starts_with("[错误]") || text.starts_with("[断开]") {
        theme::LOG_ERROR
    } else if text.starts_with("[发送]")
        || text.starts_with("[连接]")
        || text.starts_with("[未成功]")
    {
        theme::LOG_SEND
    } else if text.starts_with("[接收]") || text.starts_with("[状态]") {
        theme::LOG_OK
    } else {
        theme::LOG_MUTED
    }
}

/// 输入框样式（统一内边距与宽度）
fn text_edit<'a>(text: &'a mut String) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text).margin(egui::Margin::symmetric(10, 6))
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

    /// 页签右侧的一句话说明，降低命令选择成本
    fn hint(&self) -> &'static str {
        match self {
            CmdSel::SubmitSm => "提交短信 · 超长自动分段",
            CmdSel::DataSm => "数据短信 · 无会话关联",
            CmdSel::QuerySm => "查询消息投递状态",
            CmdSel::CancelSm => "按 Message ID 取消",
            CmdSel::ReplaceSm => "替换已提交的消息内容",
            CmdSel::BroadcastSm => "广播消息 · 仅 SMPP v5",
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
        let (dot, bg, fg, text) = if self.bound {
            (theme::OK, theme::OK_SOFT, theme::OK_TEXT, "已绑定")
        } else if self.connecting {
            (theme::WARN, theme::WARN_SOFT, theme::WARN_TEXT, "连接中")
        } else {
            (theme::DANGER, theme::DANGER_SOFT, theme::DANGER_TEXT, "未绑定")
        };
        // 连接中时圆点做呼吸动画，明确反馈"正在处理"
        let dot_alpha = if self.connecting {
            let t = ui.input(|i| i.time) as f32;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(60));
            0.45 + 0.55 * (t * 2.6).sin().abs()
        } else {
            1.0
        };
        theme::status_pill(ui, text, dot, bg, fg, dot_alpha);
        if !self.host.trim().is_empty() {
            theme::chip_mono(
                ui,
                &format!("{}:{}", self.host.trim(), self.port.trim()),
            );
        }
        theme::chip(
            ui,
            match self.bind_mode {
                BindMode::Trx => "TRX",
                BindMode::Tx => "TX",
                BindMode::Rx => "RX",
            },
        );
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

        let avail_w = ui.available_width();
        // 响应式：窄窗口收窄左栏，保底主工作区可用宽度
        let left_w = if avail_w < 900.0 { 272.0 } else { 300.0 };
        let right_w = (avail_w - left_w - theme::GAP).max(320.0);

        // 双栏：左 = 会话配置（低频），右 = 主工作区（高频，占满剩余）
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            self.connection_card(ui, left_w);
            ui.add_space(theme::GAP);
            ui.vertical(|ui| {
                ui.set_width(right_w);
                self.commands_card(ui);
                ui.add_space(theme::GAP);
                self.log_card(ui);
            });
        });
    }

    /// 左栏：连接配置 + 绑定操作
    fn connection_card(&mut self, ui: &mut egui::Ui, width: f32) {
        let total_h = ui.available_height();
        let inner_w = width - 2.0 * theme::CARD_PAD as f32 - 2.0;
        let inner_h = (total_h - 2.0 * theme::CARD_PAD as f32 - 2.0).max(0.0);

        theme::card().show(ui, |ui| {
            ui.set_width(inner_w);
            ui.set_height(inner_h);
            // Frame 内容继承父级 horizontal 布局，这里显式切回纵向
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(inner_h)
                    .show(ui, |ui| {
                        let fw = ui.available_width();

                        theme::title(ui, "连接配置");
                        ui.add_space(12.0);

                        if theme::field(ui, "Host", &mut self.host, "smsc.example.com", false, fw)
                            .lost_focus()
                        {
                            self.dirty = true;
                        }
                        ui.add_space(4.0);

                        let col = (fw - 10.0) / 2.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            if theme::field(ui, "Port", &mut self.port, "2775", false, col)
                                .lost_focus()
                            {
                                self.dirty = true;
                            }
                            ui.vertical(|ui| {
                                theme::label(ui, "版本");
                                ui.add_space(4.0);
                                egui::ComboBox::from_id_salt("smpp_version")
                                    .width(col)
                                    .selected_text(match self.version {
                                        SmppVersion::V34 => "v3.4 (0x34)",
                                        SmppVersion::V5 => "v5 (0x50)",
                                    })
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_value(
                                                &mut self.version,
                                                SmppVersion::V34,
                                                "v3.4 (0x34)",
                                            )
                                            .clicked()
                                            || ui
                                                .selectable_value(
                                                    &mut self.version,
                                                    SmppVersion::V5,
                                                    "v5 (0x50)",
                                                )
                                                .clicked()
                                        {
                                            self.dirty = true;
                                        }
                                    });
                            });
                        });
                        ui.add_space(4.0);

                        if theme::field(ui, "System ID", &mut self.system_id, "system_id", false, fw)
                            .lost_focus()
                        {
                            self.dirty = true;
                        }
                        ui.add_space(4.0);

                        if theme::field(ui, "Password", &mut self.password, "仅存内存", true, fw)
                            .lost_focus()
                        {
                            self.dirty = true;
                        }
                        ui.add_space(4.0);

                        if theme::field(
                            ui,
                            "System Type",
                            &mut self.system_type,
                            "可选",
                            false,
                            fw,
                        )
                        .lost_focus()
                        {
                            self.dirty = true;
                        }
                        ui.add_space(4.0);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            if ui
                                .checkbox(
                                    &mut self.use_tls,
                                    egui::RichText::new("TLS 加密")
                                        .size(12.0)
                                        .color(theme::TEXT_SECONDARY),
                                )
                                .changed()
                            {
                                self.dirty = true;
                            }
                            if self.use_tls
                                && ui
                                    .checkbox(
                                        &mut self.accept_invalid_certs,
                                        egui::RichText::new("忽略证书")
                                            .size(12.0)
                                            .color(theme::TEXT_SECONDARY),
                                    )
                                    .changed()
                            {
                                self.dirty = true;
                            }
                        });

                        theme::divider(ui, 8.0);

                        let modes = [BindMode::Trx, BindMode::Tx, BindMode::Rx];
                        let names = ["TRX", "TX", "RX"];
                        let selected = modes.iter().position(|m| *m == self.bind_mode).unwrap_or(0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            theme::label(ui, "绑定模式");
                            if let Some(i) = theme::tabs(ui, &names, selected) {
                                self.bind_mode = modes[i];
                                self.dirty = true;
                            }
                        });
                        ui.add_space(8.0);

                        let bind_label = if self.connecting {
                            "连接中…"
                        } else {
                            "绑定会话"
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let unbind_w = 78.0;
                            if theme::button(
                                ui,
                                bind_label,
                                BtnKind::Primary,
                                fw - unbind_w - 8.0,
                                !self.bound && !self.connecting,
                            )
                            .clicked()
                            {
                                self.bind();
                            }
                            if theme::button(ui, "断开", BtnKind::Secondary, unbind_w, self.bound)
                                .clicked()
                                && let Some(h) = &self.handle
                            {
                                h.unbind();
                            }
                        });

                        ui.add_space(10.0);
                        theme::caption(ui, "配置变更自动保存 · 密码仅存内存");
                    });
            });
        });
    }

    /// 右栏上部：命令页签 + 参数表单 + 内容编辑 + 发送
    fn commands_card(&mut self, ui: &mut egui::Ui) {
        // 窗口较矮时压缩输入框行数，保证日志区仍有可用高度
        let compact = ui.available_height() < 560.0;

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.horizontal(|ui| {
                theme::title(ui, "命令");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.cmd_sel == CmdSel::SubmitSm {
                        match codec::build_message_parts(&self.message, self.encoding, self.udh_ref)
                        {
                            Ok(parts) if !parts.is_empty() => {
                                let bits: usize =
                                    parts.iter().map(|p| p.payload.len() * 8).sum();
                                let charset = match parts[0].data_coding {
                                    0 => "GSM7",
                                    8 => "UCS2",
                                    _ => "ASCII",
                                };
                                theme::stat(ui, charset, "字符集");
                                theme::stat(
                                    ui,
                                    &format!("{} 字符", self.message.chars().count()),
                                    &format!("{bits} bit"),
                                );
                                theme::stat(ui, &format!("{} 段", parts.len()), "分段");
                            }
                            Ok(_) => {
                                theme::caption(ui, "输入内容后显示分段统计");
                            }
                            Err(e) => {
                                ui.label(
                                    egui::RichText::new(e)
                                        .size(11.0)
                                        .color(theme::DANGER_TEXT),
                                );
                            }
                        }
                    } else {
                        theme::caption(ui, self.cmd_sel.hint());
                    }
                });
            });
            ui.add_space(8.0);

            let all = CmdSel::all();
            let labels: Vec<&str> = all.iter().map(|c| c.label()).collect();
            let selected = all.iter().position(|c| *c == self.cmd_sel).unwrap_or(0);
            if let Some(i) = theme::tabs(ui, &labels, selected) {
                self.cmd_sel = all[i];
            }
            ui.add_space(10.0);

            let sel = self.cmd_sel;

            egui::Grid::new("cmd_form")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .min_col_width(56.0)
                .show(ui, |ui| {
                    // 源地址（所有命令共用）
                    theme::form_label(ui, "源地址");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let e = ui.add(
                            text_edit(&mut self.src)
                                .desired_width(170.0)
                                .hint_text("Source"),
                        );
                        combo(ui, "src_ton", "TON", &mut self.src_ton, TONS);
                        combo(ui, "src_npi", "NPI", &mut self.src_npi, NPIS);
                        if e.lost_focus() {
                            self.dirty = true;
                        }
                    });
                    ui.end_row();

                    // 目标地址（SubmitSM/DataSM）
                    if matches!(sel, CmdSel::SubmitSm | CmdSel::DataSm) {
                        theme::form_label(ui, "目标地址");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let e = ui.add(
                                text_edit(&mut self.dst)
                                    .desired_width(170.0)
                                    .hint_text("多个地址用逗号分隔"),
                            );
                            combo(ui, "dst_ton", "TON", &mut self.dst_ton, TONS);
                            combo(ui, "dst_npi", "NPI", &mut self.dst_npi, NPIS);
                            if e.lost_focus() {
                                self.dirty = true;
                            }
                        });
                        ui.end_row();
                    }

                    // Message ID（Query/Cancel/Replace）
                    if matches!(sel, CmdSel::QuerySm | CmdSel::CancelSm | CmdSel::ReplaceSm) {
                        theme::form_label(ui, "Message ID");
                        let e = ui.add(
                            text_edit(&mut self.msg_id)
                                .desired_width(220.0)
                                .hint_text("待查询/操作的消息 ID"),
                        );
                        if e.lost_focus() {
                            self.dirty = true;
                        }
                        ui.end_row();
                    }

                    // 编码 + 回执
                    if matches!(
                        sel,
                        CmdSel::SubmitSm | CmdSel::DataSm | CmdSel::ReplaceSm | CmdSel::BroadcastSm
                    ) {
                        theme::form_label(ui, "编码");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            egui::ComboBox::from_id_salt("encoding")
                                .width(150.0)
                                .selected_text(match self.encoding {
                                    EncodingMode::Auto => "自动 (GSM-7/UCS-2)",
                                    EncodingMode::Ascii => "ASCII",
                                    EncodingMode::Gsm7 => "GSM-7",
                                    EncodingMode::Ucs2 => "UCS-2",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut self.encoding,
                                        EncodingMode::Auto,
                                        "自动 (GSM-7/UCS-2)",
                                    );
                                    ui.selectable_value(
                                        &mut self.encoding,
                                        EncodingMode::Ascii,
                                        "ASCII",
                                    );
                                    ui.selectable_value(
                                        &mut self.encoding,
                                        EncodingMode::Gsm7,
                                        "GSM-7",
                                    );
                                    ui.selectable_value(
                                        &mut self.encoding,
                                        EncodingMode::Ucs2,
                                        "UCS-2",
                                    );
                                });
                            theme::caption(ui, "回执");
                            egui::ComboBox::from_id_salt("dlr")
                                .width(96.0)
                                .selected_text(if self.req_dlr { "MC 回执" } else { "无" })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.req_dlr, true, "MC 回执");
                                    ui.selectable_value(&mut self.req_dlr, false, "无");
                                });
                        });
                        ui.end_row();
                    }
                });

            // 内容编辑 + 示例
            if matches!(
                sel,
                CmdSel::SubmitSm | CmdSel::DataSm | CmdSel::ReplaceSm | CmdSel::BroadcastSm
            ) {
                ui.add_space(4.0);
                theme::label(ui, "短信内容");
                ui.add(
                    egui::TextEdit::multiline(&mut self.message)
                        .hint_text("输入短信内容…")
                        .desired_rows(if compact { 2 } else { 3 })
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(10, 8)),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    theme::caption(ui, "示例");
                    if theme::button(ui, "GSM · 1 段", BtnKind::Ghost, 0.0, true).clicked() {
                        self.message = "Hello, world! This is a GSM-7 single part SMS.".into();
                    }
                    if theme::button(ui, "UCS-2 · 1 段", BtnKind::Ghost, 0.0, true).clicked() {
                        self.message = "你好，世界！这是一条 UCS-2 单段测试短信。".into();
                    }
                    if theme::button(ui, "GSM · 3 段", BtnKind::Ghost, 0.0, true).clicked() {
                        self.message = format!("{}END", "abc123 ".repeat(50));
                    }
                    if theme::button(ui, "UCS-2 · 3 段", BtnKind::Ghost, 0.0, true).clicked() {
                        self.message = "中文测试短信，".repeat(28);
                    }
                    if theme::button(ui, "清空", BtnKind::Ghost, 0.0, !self.message.is_empty())
                        .clicked()
                    {
                        self.message.clear();
                    }
                });
            }

            // BroadcastSM 仅 v5 提示
            if sel == CmdSel::BroadcastSm && self.version != SmppVersion::V5 {
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(theme::WARN_SOFT)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(
                                "BroadcastSM 仅 SMPP v5 支持，请先切换版本并以 v5 重新绑定",
                            )
                            .size(11.5)
                            .color(theme::WARN_TEXT),
                        );
                    });
            }

            // 底部：实时统计 + 主操作按钮
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if sel == CmdSel::SubmitSm {
                        "发送短信"
                    } else {
                        "执行命令"
                    };
                    let action = theme::button(ui, label, BtnKind::Primary, 120.0, self.bound);
                    if action.clicked() {
                        if sel == CmdSel::SubmitSm {
                            self.submit();
                        } else {
                            self.send_other();
                        }
                    }
                    if !self.bound {
                        action.on_hover_text("请先绑定会话");
                    }
                });
            });
        });
    }

    /// 右栏下部：日志控制台
    fn log_card(&mut self, ui: &mut egui::Ui) {
        let total_h = ui.available_height();
        // 高度自适应：精确吃掉剩余空间，避免窗口缩小时卡片被裁切
        let inner_h = (total_h - 2.0 * theme::CARD_PAD as f32 - 2.0).max(60.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(inner_h);
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                theme::title(ui, "日志");
                theme::chip(ui, &format!("{} 条", self.log.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::button(ui, "清空", BtnKind::Ghost, 0.0, !self.log.is_empty()).clicked()
                    {
                        self.log.clear();
                    }
                    ui.add(
                        text_edit(&mut self.log_filter)
                            .desired_width(180.0)
                            .hint_text("过滤关键字"),
                    );
                });
            });
            ui.add_space(8.0);

            let console_h = (ui.available_height() - 6.0).max(40.0);
            egui::Frame::new()
                .fill(theme::LOG_BG)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_size(egui::vec2(
                        ui.available_width(),
                        (console_h - 24.0).max(16.0),
                    ));
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .max_height((console_h - 24.0).max(16.0))
                        .show(ui, |ui| {
                            let filter = self.log_filter.trim().to_lowercase();
                            let mut shown = 0usize;
                            for entry in &self.log {
                                if !filter.is_empty()
                                    && !entry.text.to_lowercase().contains(&filter)
                                {
                                    continue;
                                }
                                shown += 1;
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.label(
                                        egui::RichText::new(&entry.text)
                                            .monospace()
                                            .size(12.0)
                                            .line_height(Some(18.0))
                                            .color(entry.color),
                                    );
                                    if let Some(id) = &entry.copy
                                        && theme::mini_button(ui, "复制").clicked()
                                    {
                                        ui.ctx().copy_text(id.clone());
                                    }
                                });
                            }
                            if shown == 0 {
                                ui.add_space(10.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        egui::RichText::new(if self.log.is_empty() {
                                            "暂无日志，绑定会话后开始记录"
                                        } else {
                                            "没有匹配的日志"
                                        })
                                        .size(11.0)
                                        .color(theme::LOG_MUTED),
                                    );
                                });
                            }
                        });
                });
        });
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
