//! SMPP 客户端 GUI 面板：连接配置、发送短信、接收日志。

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::smpp::client::{
    BindMode, LoadEvent, SmppConfig, SmppEvent, SmppHandle, spawn_load_session, spawn_session,
};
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

/// 折叠态左栏宽度（窄条）
const RAIL_W: f32 = 52.0;

/// 全部发完后等待剩余响应的宽限期（秒），从最后一条发出的时刻起算
const RESP_GRACE_SECS: f64 = 60.0;

/// 日志条目：文本 + 颜色 + 可复制的 message_id
struct LogEntry {
    text: String,
    color: egui::Color32,
    copy: Option<String>,
}

/// 语义日志末尾拼接原始 PDU hex
fn with_pdu(mut line: String, raw: &str) -> String {
    if !raw.is_empty() {
        line.push_str(" | PDU: ");
        line.push_str(raw);
    }
    line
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

/// 单条日志的分段着色：方向徽章 / 解析正文 / 原始 PDU 三段不同颜色
fn log_job(entry: &LogEntry) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};

    let mono = |size: f32| egui::FontId::monospace(size);
    let fmt = |color: egui::Color32, size: f32| TextFormat {
        font_id: mono(size),
        color,
        line_height: Some(17.0),
        ..Default::default()
    };

    let mut job = LayoutJob::default();
    let (head, tail_pdu) = match entry.text.split_once(" | PDU: ") {
        Some((h, p)) => (h, Some(p)),
        None => (entry.text.as_str(), None),
    };
    let (head, inline_pdu) = match head.split_once("接收 PDU: ") {
        Some((h, p)) => (h, Some(p)),
        None => (head, None),
    };

    // 方向标签（[发送]/[接收]/[会话]…）用徽章底色
    let mut rest = head;
    if rest.starts_with('[')
        && let Some(end) = rest.find(']')
    {
        job.append(
            &rest[..=end],
            0.0,
            TextFormat {
                font_id: mono(11.5),
                color: entry.color,
                background: theme::LOG_TAG_BG,
                line_height: Some(17.0),
                ..Default::default()
            },
        );
        rest = &rest[end + 1..];
    }

    // 解析正文：成功/失败/错误单独着色
    let mut buf = rest;
    while !buf.is_empty() {
        let hit = [("成功", theme::LOG_OK), ("失败", theme::LOG_ERROR), ("错误", theme::LOG_ERROR)]
            .iter()
            .filter_map(|(kw, c)| buf.find(kw).map(|i| (i, *kw, *c)))
            .min_by_key(|(i, _, _)| *i);
        match hit {
            Some((i, kw, color)) => {
                if i > 0 {
                    job.append(&buf[..i], 0.0, fmt(entry.color, 12.0));
                }
                job.append(kw, 0.0, fmt(color, 12.0));
                buf = &buf[i + kw.len()..];
            }
            None => {
                job.append(buf, 0.0, fmt(entry.color, 12.0));
                break;
            }
        }
    }

    // 原始 PDU：琥珀色标签 + 按协议结构着色（头部四个字段各自颜色，BODY 灰蓝）
    if let Some(pdu) = tail_pdu.or(inline_pdu) {
        job.append("  ", 0.0, fmt(theme::LOG_MUTED, 12.0));
        job.append(
            " ||",
            0.0,
            TextFormat {
                font_id: mono(11.0),
                color: theme::LOG_PDU_SEP,
                background: theme::LOG_TAG_BG,
                line_height: Some(17.0),
                ..Default::default()
            },
        );
        // 前 16 字节为头部，按 4 个字段分组着色；其余为 BODY
        let toks: Vec<&str> = pdu.split_whitespace().collect();
        let (header, body) = toks.split_at(toks.len().min(16));
        for (i, field) in header.chunks(4).enumerate() {
            let color = match i {
                0 => theme::LOG_HDR_LEN,
                1 => theme::LOG_HDR_CMD,
                2 => theme::LOG_HDR_STATUS,
                _ => theme::LOG_HDR_SEQ,
            };
            job.append(
                &format!(" {}", field.join(" ")),
                0.0,
                TextFormat {
                    font_id: mono(11.0),
                    color,
                    background: theme::LOG_PDU_BG,
                    line_height: Some(17.0),
                    ..Default::default()
                },
            );
        }
        if !body.is_empty() {
            job.append(
                &format!(" {}", body.join(" ")),
                0.0,
                TextFormat {
                    font_id: mono(11.0),
                    color: theme::LOG_PDU,
                    background: theme::LOG_PDU_BG,
                    line_height: Some(17.0),
                    ..Default::default()
                },
            );
        }
    }
    job
}

/// 输入框样式（统一内边距与宽度）
fn text_edit<'a>(text: &'a mut String) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text).margin(egui::Margin::symmetric(10, 6))
}

/// 日志卡片统计条：指令名 + 发送 command_id + 接收 command_id（顺序固定）
/// 发送侧为 None 表示该指令不由本端主动发送，恒为 0。
const CMD_STATS: &[(&str, Option<u32>, u32)] = &[
    (
        "BindReceiver/Resp",
        Some(codec::BIND_RECEIVER),
        codec::BIND_RECEIVER_RESP,
    ),
    (
        "BindTransmitter/Resp",
        Some(codec::BIND_TRANSMITTER),
        codec::BIND_TRANSMITTER_RESP,
    ),
    (
        "BindTransceiver/Resp",
        Some(codec::BIND_TRANSCEIVER),
        codec::BIND_TRANSCEIVER_RESP,
    ),
    ("Unbind/Resp", Some(codec::UNBIND), codec::UNBIND_RESP),
    (
        "SubmitSM/Resp",
        Some(codec::SUBMIT_SM),
        codec::SUBMIT_SM_RESP,
    ),
    // 接收侧 DeliverSM 需要回 deliver_sm_resp，故发送侧统计该响应
    (
        "DeliverSM/Resp",
        Some(codec::DELIVER_SM_RESP),
        codec::DELIVER_SM,
    ),
    ("QuerySM/Resp", Some(codec::QUERY_SM), codec::QUERY_SM_RESP),
    ("CancelSM/Resp", Some(codec::CANCEL_SM), codec::CANCEL_SM_RESP),
    (
        "ReplaceSM/Resp",
        Some(codec::REPLACE_SM),
        codec::REPLACE_SM_RESP,
    ),
    ("DataSM/Resp", Some(codec::DATA_SM), codec::DATA_SM_RESP),
    (
        "EnquireLink/Resp",
        Some(codec::ENQUIRE_LINK),
        codec::ENQUIRE_LINK_RESP,
    ),
];

/// 指令收发统计小胶囊（比 theme::chip 更紧凑，避免撑高日志卡片）
fn cmd_stat_pill(ui: &mut egui::Ui, name: &str, sent: u64, recv: u64) {
    // 先按不换行测出尺寸，再整块占位绘制：
    // 这样 horizontal_wrapped 能提前知道宽度，宽度不足时整枚移到下一行
    let text = format!("{name}: {sent}/{recv}");
    let font = egui::FontId::proportional(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(text, font, theme::TEXT_SECONDARY);
    let size = egui::vec2(galley.size().x + 10.0, galley.size().y + 2.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, theme::SURFACE_SOFT);
    painter.rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(1.0, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + egui::vec2(5.0, 1.0), galley, theme::TEXT_SECONDARY);
}

/// data_coding → 字符集名称（用于分段/内容统计展示）
fn charset_name(data_coding: u8) -> &'static str {
    match data_coding {
        0 => "GSM7",
        1 => "ASCII",
        8 => "UCS2",
        _ => "未知",
    }
}

/// 本机出口 IP：向目标地址发起一次 UDP connect（不发送数据），读取系统选定的本地地址
/// 先按 IPv4 尝试，目标仅解析到 IPv6 时再按 IPv6 尝试
fn local_ip_for(host: &str, port: u16) -> Option<String> {
    for bind in ["0.0.0.0:0", "[::]:0"] {
        let Ok(sock) = std::net::UdpSocket::bind(bind) else {
            continue;
        };
        if sock.connect((host, port)).is_err() {
            continue;
        }
        if let Ok(addr) = sock.local_addr() {
            let ip = addr.ip();
            if !ip.is_unspecified() {
                return Some(ip.to_string());
            }
        }
    }
    None
}

/// 本机是否有全局 IPv6 出口（不发包，仅让系统按路由选源地址并校验地址类型）
fn has_global_ipv6() -> bool {
    let Ok(sock) = std::net::UdpSocket::bind("[::]:0") else {
        return false;
    };
    if sock.connect(("2606:4700:4700::1111", 80)).is_err() {
        return false;
    }
    match sock.local_addr().map(|a| a.ip()) {
        Ok(std::net::IpAddr::V6(v6)) => {
            let seg0 = v6.segments()[0];
            // 排除未指定 / 环回 / 链路本地(fe80::/10) / 唯一本地(fc00::/7)
            !(v6.is_unspecified()
                || v6.is_loopback()
                || seg0 & 0xffc0 == 0xfe80
                || seg0 & 0xfe00 == 0xfc00)
        }
        _ => false,
    }
}

/// 查询本机外网 IP：并发请求多个公共回显服务
/// 无 IPv6 出口时拿到 IPv4 立即返回；有 v6 出口时多等 500ms 争取 IPv6
fn fetch_wan_ip() -> Option<String> {
    const URLS: [&str; 6] = [
        "https://6.ipw.cn",        // 纯 IPv6（国内节点，最快）
        "https://4.ipw.cn",        // IPv4（国内节点）
        "https://api6.ipify.org",  // 纯 IPv6
        "https://api64.ipify.org", // 双栈，按连通性返回 v4/v6
        "http://api64.ipify.org",  // 双栈（无 TLS 握手）
        "https://ifconfig.me/ip",  // 兜底
    ];
    let (tx, rx) = mpsc::channel();
    for url in URLS {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let ip = ureq::get(url)
                .timeout(Duration::from_secs(3))
                .call()
                .ok()
                .and_then(|r| r.into_string().ok())
                .map(|b| b.trim().to_string())
                .filter(|s| s.parse::<std::net::IpAddr>().is_ok());
            let _ = tx.send(ip);
        });
    }
    drop(tx);

    let overall = Instant::now() + Duration::from_secs(3);
    // 仅在本机确实有全局 IPv6 出口时才为首个 v4 结果多等一会儿以争取 v6
    let v6_grace = if has_global_ipv6() {
        Duration::from_millis(500)
    } else {
        Duration::ZERO
    };
    let mut v4: Option<String> = None;
    let mut deadline = overall;
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match rx.recv_timeout(deadline - now) {
            Ok(Some(ip)) if ip.contains(':') => return Some(ip),
            Ok(Some(ip)) => {
                if v4.is_none() {
                    v4 = Some(ip);
                    // 只在首个 v4 到达时设定一次宽限，避免被后续响应不断推迟
                    deadline = deadline.min(Instant::now() + v6_grace);
                }
            }
            Ok(None) => {}
            Err(_) => break,
        }
    }
    v4
}

/// 当前本地时间（HH:MM:SS），用于负载测试起止时间展示
fn now_hms() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// 把墙钟时刻格式化为本地 HH:MM:SS
fn hms_of(t: std::time::SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = t.into();
    dt.format("%H:%M:%S").to_string()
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

/// 负载测试连接（每个线程一条独立会话）
struct LoadWorker {
    handle: SmppHandle,
    bound: bool,
    /// 本连接已发出的条数
    sent: usize,
    /// 下一条的发送时刻
    next: Instant,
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
    /// 本机出口 IP（连接时探测，顶部状态区展示）
    local_ip: String,
    /// 外网 IP（启动与绑定时后台探测），为空表示未取到
    wan_ip: String,
    /// 外网 IP 探测结果通道
    wan_rx: Option<Receiver<Option<String>>>,
    cmd_sel: CmdSel,
    /// 顶层页签：false=消息发送，true=负载测试
    show_load_test: bool,
    msg_id: String,
    bound: bool,
    handle: Option<SmppHandle>,
    events: Option<Receiver<SmppEvent>>,
    log: Vec<LogEntry>,
    /// 日志关键字过滤（不持久化）
    log_filter: String,
    /// 按 SMPP 指令统计的发送数（command_id -> 次数）
    cmd_sent: HashMap<u32, u64>,
    /// 按 SMPP 指令统计的接收数（command_id -> 次数）
    cmd_recv: HashMap<u32, u64>,
    dirty: bool,
    /// 左栏手动展开；false 时折叠为窄条，鼠标悬停可临时展开
    sidebar_pinned: bool,
    /// 折叠态下鼠标是否悬停在左栏热区（用于临时展开）
    sidebar_hover: bool,
    // ---------- 负载测试 ----------
    /// 线程数（单连接下模拟的并发窗口）
    load_threads: String,
    /// 每个线程的消息数
    load_per_thread: String,
    /// 消息间隔（毫秒）
    load_interval_ms: String,
    /// 初始化各线程连接的间隔（毫秒）
    load_init_ms: String,
    /// 待创建的连接数（由独立计时线程按间隔逐条建连）
    load_init_pending: usize,
    /// 新建连接句柄通道：UI 每帧取回并加入 load_workers
    load_new_rx: Option<mpsc::Receiver<SmppHandle>>,
    load_running: bool,
    load_sent: usize,
    load_ok: usize,
    load_fail: usize,
    /// 限流错误（status=0x58）计数
    load_throttled: usize,
    /// 统计窗口：本轮测试开始后保持为 true，结束后仍接收迟到的响应，重置时关闭
    load_collecting: bool,
    load_start: Option<Instant>,
    /// 结束时刻（None 表示未结束或运行中）
    load_end: Option<Instant>,
    /// 开始/结束的墙钟时间（HH:MM:SS，用于结果展示）
    load_begin_at: Option<String>,
    load_end_at: Option<String>,
    /// 最后一条消息发出的时刻（用于"发送耗时"口径）
    load_last_send: Option<Instant>,
    /// 开始时刻的墙钟时间，用于换算"发送结束时间"
    load_start_sys: Option<std::time::SystemTime>,
    load_next: Option<Instant>,
    /// 已发出但尚未收到响应的 sequence_number
    load_seqs: HashSet<u32>,
    /// 每个线程使用独立连接（多连接模式）
    load_multi: bool,
    /// 多连接模式下的会话（与线程数一一对应）
    load_workers: Vec<LoadWorker>,
    /// 所有 worker 共用的负载事件接收端
    load_ev_rx: Option<Receiver<LoadEvent>>,
    /// 连接初始化后自动开始测试
    load_pending_start: bool,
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
            local_ip: String::new(),
            wan_ip: String::new(),
            wan_rx: None,
            show_load_test: false,
            msg_id: String::new(),
            bound: false,
            handle: None,
            events: None,
            log: Vec::new(),
            log_filter: String::new(),
            cmd_sent: HashMap::new(),
            cmd_recv: HashMap::new(),
            dirty: false,
            sidebar_pinned: true,
            sidebar_hover: false,
            load_threads: "10".into(),
            load_per_thread: "10".into(),
            load_interval_ms: "100".into(),
            load_init_ms: "10".into(),
            load_init_pending: 0,
            load_new_rx: None,
            load_running: false,
            load_sent: 0,
            load_ok: 0,
            load_fail: 0,
            load_throttled: 0,
            load_collecting: false,
            load_start: None,
            load_end: None,
            load_begin_at: None,
            load_end_at: None,
            load_last_send: None,
            load_start_sys: None,
            load_next: None,
            load_seqs: HashSet::new(),
            load_multi: true,
            load_workers: Vec::new(),
            load_ev_rx: None,
            load_pending_start: false,
        }
    }

    pub fn from_persist(p: SmppPersist, cached_wan_ip: String) -> Self {
        let mut ui = SmppUi::new();
        // 先展示上次探测到的外网 IP，再后台刷新，避免每次启动都等待网络
        ui.wan_ip = cached_wan_ip;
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
        // Host 已是 IP（无需 DNS）时立即得到本机出口 IP，先给出一个可见结果
        if let (Ok(ip), Ok(port)) = (
            ui.host.trim().parse::<std::net::IpAddr>(),
            ui.port.trim().parse::<u16>(),
        ) {
            ui.local_ip = local_ip_for(&ip.to_string(), port).unwrap_or_default();
        }
        // 启动即后台探测外网 IP，不阻塞首帧
        ui.refresh_wan_ip();
        ui
    }

    /// 当前展示的外网 IP（用于持久化缓存）
    pub fn wan_ip(&self) -> &str {
        &self.wan_ip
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
        self.log.push(LogEntry {
            color: log_color(&line),
            text: line,
            copy: None,
        });
        if self.log.len() > 500 {
            self.log.drain(..self.log.len() - 500);
        }
    }

    /// 带可复制 message_id 的日志条目
    fn push_log_copy(&mut self, line: String, msg_id: String) {
        self.log.push(LogEntry {
            color: log_color(&line),
            text: line,
            copy: Some(msg_id),
        });
        if self.log.len() > 500 {
            self.log.drain(..self.log.len() - 500);
        }
    }

    /// 处理会话事件
    fn poll(&mut self) {
        // 外网 IP 探测结果（后台线程回传）
        if let Some(rx) = &self.wan_rx
            && let Ok(res) = rx.try_recv()
        {
            self.wan_rx = None;
            // 探测失败时保留上次结果（含缓存），避免把可用 IP 清空
            if let Some(ip) = res
                && ip != self.wan_ip
            {
                self.wan_ip = ip;
                // 标记脏数据，让外层把新的外网 IP 写入配置缓存
                self.dirty = true;
            }
        }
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
                SmppEvent::SubmitResp {
                    seq,
                    status,
                    message_id,
                    raw,
                } => {
                    // 负载测试：只统计本测试发出的请求
                    if self.load_seqs.remove(&seq) {
                        if status == 0 {
                            self.load_ok += 1;
                        } else if status == 0x58 {
                            // 限流错误单独统计，不计入失败
                            self.load_throttled += 1;
                        } else {
                            self.load_fail += 1;
                        }
                    }
                    if status == 0 {
                        self.push_log_copy(
                            with_pdu(
                                format!("[接收] SubmitSMResp seq={seq} 成功 msg_id={message_id}"),
                                &raw,
                            ),
                            message_id,
                        );
                    } else {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] SubmitSMResp seq={seq} 失败 0x{status:08X} ({})",
                                codec::status_desc(status)
                            ),
                            &raw,
                        ));
                    }
                }
                SmppEvent::SubmitMultiResp {
                    seq,
                    status,
                    message_id,
                    unsuccess,
                    raw,
                } => {
                    if status == 0 {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] SubmitMultiResp seq={seq} 成功 msg_id={message_id} 未成功={} 个",
                                unsuccess.len()
                            ),
                            &raw,
                        ));
                        for (ton, _npi, addr, err) in unsuccess {
                            self.push_log(format!(
                                "[未成功] TON={ton} {addr} 错误 0x{err:08X} ({})",
                                codec::status_desc(err)
                            ));
                        }
                    } else {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] SubmitMultiResp seq={seq} 失败 0x{status:08X} ({})",
                                codec::status_desc(status)
                            ),
                            &raw,
                        ));
                    }
                }
                SmppEvent::Deliver {
                    src,
                    dst,
                    text,
                    summary,
                    raw,
                } => {
                    self.push_log(with_pdu(
                        format!("[接收] DeliverSM {src} -> {dst} ({summary}): {text}"),
                        &raw,
                    ));
                }
                SmppEvent::QueryResp {
                    seq,
                    status,
                    message_id,
                    state,
                    final_date,
                    raw,
                } => {
                    if status == 0 {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] QuerySMResp seq={seq} id={message_id} 状态={} 完成={final_date}",
                                codec::message_state_text(state)
                            ),
                            &raw,
                        ));
                    } else {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] QuerySMResp seq={seq} 失败 0x{status:08X} ({})",
                                codec::status_desc(status)
                            ),
                            &raw,
                        ));
                    }
                }
                SmppEvent::CancelResp {
                    seq,
                    status,
                    message_id,
                    raw,
                } => {
                    if status == 0 {
                        self.push_log(with_pdu(
                            format!("[接收] CancelSMResp seq={seq} 取消成功 id={message_id}"),
                            &raw,
                        ));
                    } else {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] CancelSMResp seq={seq} 失败 0x{status:08X} ({})",
                                codec::status_desc(status)
                            ),
                            &raw,
                        ));
                    }
                }
                SmppEvent::ReplaceResp {
                    seq,
                    status,
                    message_id,
                    raw,
                } => {
                    if status == 0 {
                        self.push_log(with_pdu(
                            format!("[接收] ReplaceSMResp seq={seq} 替换成功 id={message_id}"),
                            &raw,
                        ));
                    } else {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] ReplaceSMResp seq={seq} 失败 0x{status:08X} ({})",
                                codec::status_desc(status)
                            ),
                            &raw,
                        ));
                    }
                }
                SmppEvent::DataResp {
                    seq,
                    status,
                    message_id,
                    raw,
                } => {
                    if status == 0 {
                        self.push_log_copy(
                            with_pdu(
                                format!("[接收] DataSMResp seq={seq} 成功 msg_id={message_id}"),
                                &raw,
                            ),
                            message_id,
                        );
                    } else {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] DataSMResp seq={seq} 失败 0x{status:08X} ({})",
                                codec::status_desc(status)
                            ),
                            &raw,
                        ));
                    }
                }
                SmppEvent::BroadcastResp {
                    seq,
                    status,
                    message_id,
                    raw,
                } => {
                    if status == 0 {
                        self.push_log_copy(
                            with_pdu(
                                format!(
                                    "[接收] BroadcastSMResp seq={seq} 成功 broadcast_id={message_id}"
                                ),
                                &raw,
                            ),
                            message_id,
                        );
                    } else {
                        self.push_log(with_pdu(
                            format!(
                                "[接收] BroadcastSMResp seq={seq} 失败 0x{status:08X} ({})",
                                codec::status_desc(status)
                            ),
                            &raw,
                        ));
                    }
                }
                SmppEvent::Sent { text, cmd } => {
                    *self.cmd_sent.entry(cmd).or_insert(0) += 1;
                    self.push_log(format!("[发送] {text}"));
                }
                SmppEvent::RecvPdu { cmd } => {
                    *self.cmd_recv.entry(cmd).or_insert(0) += 1;
                }
                SmppEvent::Stat { cmd, sent } => {
                    // 自动应答类 PDU：只计数不写日志
                    let map = if sent {
                        &mut self.cmd_sent
                    } else {
                        &mut self.cmd_recv
                    };
                    *map.entry(cmd).or_insert(0) += 1;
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
            (
                theme::DANGER,
                theme::DANGER_SOFT,
                theme::DANGER_TEXT,
                "未绑定",
            )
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
        // 右端先放本机 IP，再放绑定状态，形成「… 绑定状态 本机IP」的顺序
        // 优先展示外网 IP（IPv4/IPv6 均可），取不到时回退到本机出口 IP
        if !self.wan_ip.is_empty() {
            theme::chip_mono(ui, &format!("本机 {}", self.wan_ip));
        } else if !self.local_ip.is_empty() {
            theme::chip_mono(ui, &format!("本机 {}", self.local_ip));
        } else if self.wan_rx.is_some() {
            // 探测中给出即时反馈，避免看起来"没反应"
            theme::chip_mono(ui, "本机 检测中…");
        }
        theme::status_pill(ui, text, dot, bg, fg, dot_alpha);
        if !self.host.trim().is_empty() {
            theme::chip_mono(ui, &format!("{}:{}", self.host.trim(), self.port.trim()));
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

    /// 后台刷新外网 IP（不阻塞 UI，失败则清空显示）
    fn refresh_wan_ip(&mut self) {
        if self.wan_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.wan_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(fetch_wan_ip());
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
        // 记录本机出口 IP，供顶部状态区展示
        self.local_ip = local_ip_for(self.host.trim(), port).unwrap_or_default();
        self.refresh_wan_ip();
        self.handle = Some(handle);
        self.events = Some(events);
        self.connecting = true;
        self.push_log(format!("[连接] 正在连接 {}:{} ...", self.host, port));
    }

    /// 断开主会话（负载测试连接一并关闭）
    fn disconnect(&mut self) {
        self.stop_load("会话断连");
        self.close_load_workers();
        if let Some(h) = &self.handle {
            h.unbind();
        }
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
        // 规范限制：number_of_dests 1..254，source_addr/destination_addr 最长 21 octets
        if dests.len() > 254 {
            self.push_log("[错误] 目标地址超过 254 个".into());
            return;
        }
        if let Some((_, _, addr)) = dests.iter().find(|(_, _, a)| a.len() > 21) {
            self.push_log(format!("[错误] 目标地址超过 21 字节: {addr}"));
            return;
        }
        if self.src.trim().len() > 21 {
            self.push_log("[错误] 源地址超过 21 字节".into());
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
        // 发送日志由会话线程统一输出（语义 + 原始 PDU hex）
        for part in &parts {
            if dests.len() > 1 {
                handle.submit_multi(codec::SubmitMulti {
                    dests: dests.clone(),
                    esm_class: part.esm_class,
                    registered_delivery: if self.req_dlr { 1 } else { 0 },
                    data_coding: part.data_coding,
                    payload: part.payload.clone(),
                });
            } else {
                let (dst_ton, dst_npi, dst) = &dests[0];
                handle.submit(codec::SubmitSm {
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
        // 规范限制：source_addr/destination_addr 最长 21 octets
        if self.src.trim().len() > 21 {
            self.push_log("[错误] 源地址超过 21 字节".into());
            return;
        }
        if sel == CmdSel::DataSm {
            // data_sm 只有单个 destination_addr，且没有 short_message 字段，
            // 内容必须走 message_payload TLV，空内容会被网关判为非法长度
            let dst = self.dst.trim();
            if dst.is_empty() {
                self.push_log("[错误] DataSM 目标地址不能为空".into());
                return;
            }
            if dst.contains(',') || dst.contains(';') {
                self.push_log("[错误] DataSM 仅支持单个目标地址，请移除分隔符".into());
                return;
            }
            if dst.len() > 21 {
                self.push_log("[错误] 目标地址超过 21 字节".into());
                return;
            }
            if self.message.is_empty() {
                self.push_log("[错误] DataSM 内容不能为空（内容经 message_payload TLV 传输）".into());
                return;
            }
        }
        if sel == CmdSel::BroadcastSm {
            // BroadcastSM 仅 SMPP v5 存在
            if self.version != SmppVersion::V5 {
                self.push_log(
                    "[错误] BroadcastSM 仅 SMPP v5 支持，请先切换版本并以 v5 重新绑定".into(),
                );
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
                let (data_coding, payload) =
                    match codec::encode_message(&self.message, self.encoding) {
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
                    // data_sm 的 esm_class bit0-1 表达 SMSC 回执请求
                    esm_class: if self.req_dlr { 0x01 } else { 0x00 },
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
                let (data_coding, payload) =
                    match codec::encode_message(&self.message, self.encoding) {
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
                let (data_coding, payload) =
                    match codec::encode_message(&self.message, self.encoding) {
                        Ok(v) => v,
                        Err(e) => {
                            self.push_log(format!("[错误] {e}"));
                            return;
                        }
                    };
                handle.broadcast_sm(codec::BroadcastSm {
                    src_ton: self.src_ton,
                    src_npi: self.src_npi,
                    src: self.src.trim().to_string(),
                    data_coding,
                    payload,
                });
            }
        }
    }

    // ---------- 负载测试 ----------

    fn load_threads_num(&self) -> usize {
        self.load_threads.trim().parse().unwrap_or(0)
    }

    fn load_per_thread_num(&self) -> usize {
        self.load_per_thread.trim().parse().unwrap_or(0)
    }

    /// 消息间隔（毫秒）
    fn load_interval(&self) -> usize {
        self.load_interval_ms.trim().parse().unwrap_or(0)
    }

    /// 计划总条数 = 线程数 × 消息数/线程
    fn load_total_num(&self) -> usize {
        self.load_threads_num()
            .saturating_mul(self.load_per_thread_num())
    }

    /// 计划速率（条/秒）= 线程数 × 1000 / 间隔ms
    fn load_rate(&self) -> f64 {
        let interval = self.load_interval();
        if interval == 0 {
            return 0.0;
        }
        self.load_threads_num() as f64 * 1000.0 / interval as f64
    }

    /// 总耗时（秒）：运行中取当前时刻，结束后冻结，未开始为 0
    fn load_elapsed(&self) -> f64 {
        match (self.load_start, self.load_end) {
            (Some(s), Some(e)) => (e - s).as_secs_f64().max(0.0),
            (Some(s), None) if self.load_running => s.elapsed().as_secs_f64(),
            _ => 0.0,
        }
    }

    /// 是否已有可展示/可重置的测试数据
    fn load_has_data(&self) -> bool {
        self.load_sent > 0 || self.load_ok > 0 || self.load_fail > 0 || self.load_throttled > 0
    }

    /// 已发出但还没收到响应的条数（成功+失败+限流+未响应 = 实际发送）
    fn load_unanswered(&self) -> usize {
        self.load_sent
            .saturating_sub(self.load_ok + self.load_fail + self.load_throttled)
    }

    /// 结束计时并返回总耗时（秒）
    fn close_load_timer(&mut self) -> f64 {
        self.load_running = false;
        self.load_next = None;
        self.load_end = Some(Instant::now());
        self.load_end_at = Some(now_hms());
        self.load_elapsed()
    }

    /// 清空测试结果
    fn reset_load(&mut self) {
        self.load_sent = 0;
        self.load_ok = 0;
        self.load_fail = 0;
        self.load_throttled = 0;
        self.load_start = None;
        self.load_end = None;
        self.load_begin_at = None;
        self.load_end_at = None;
        self.load_last_send = None;
        self.load_start_sys = None;
        self.load_next = None;
        self.load_seqs.clear();
        self.load_collecting = false;
    }

    /// 多连接模式下已绑定成功的连接数
    fn load_bound_count(&self) -> usize {
        self.load_workers.iter().filter(|w| w.bound).count()
    }

    /// 多连接模式是否就绪（连接数等于线程数且全部已绑定）
    fn load_workers_ready(&self) -> bool {
        !self.load_workers.is_empty()
            && self.load_workers.len() == self.load_threads_num()
            && self.load_workers.iter().all(|w| w.bound)
    }

    /// 为每个线程建立一条独立会话；失败返回 false（已记录日志）
    fn init_load_workers(&mut self) -> bool {
        self.close_load_workers();
        let threads = self.load_threads_num();
        if threads == 0 {
            self.push_log("[错误] 线程数需大于 0".into());
            return false;
        }
        let port: u16 = match self.port.trim().parse() {
            Ok(p) => p,
            Err(_) => {
                self.push_log("[错误] 端口格式错误".into());
                return false;
            }
        };
        if self.host.trim().is_empty() {
            self.push_log("[错误] 主机地址不能为空".into());
            return false;
        }
        if self.system_id.trim().is_empty() {
            self.push_log("[错误] System ID 不能为空".into());
            return false;
        }
        // submit_sm 仅允许 TX/TRX，RX 需强制为 TX
        let bind_mode = if self.bind_mode == BindMode::Rx {
            BindMode::Tx
        } else {
            self.bind_mode
        };
        let cfg = SmppConfig {
            host: self.host.trim().to_string(),
            port,
            system_id: self.system_id.trim().to_string(),
            password: self.password.clone(),
            system_type: self.system_type.trim().to_string(),
            use_tls: self.use_tls,
            accept_invalid_certs: self.accept_invalid_certs,
            bind_mode,
            version: self.version,
        };
        let (tx, rx) = mpsc::channel::<LoadEvent>();
        let init_ms = self.load_init_interval();
        self.load_ev_rx = Some(rx);
        // 建连放在独立线程里按固定间隔逐条进行，不受界面帧率影响
        let (new_tx, new_rx) = mpsc::channel::<SmppHandle>();
        self.load_new_rx = Some(new_rx);
        self.load_init_pending = threads;
        let step = Duration::from_millis(init_ms);
        let session_cfg = cfg.clone();
        std::thread::spawn(move || {
            for i in 0..threads {
                if i > 0 && !step.is_zero() {
                    std::thread::sleep(step);
                }
                let handle = spawn_load_session(session_cfg.clone(), tx.clone());
                if let Err(e) = new_tx.send(handle) {
                    // 界面已取消建连：释放该会话后退出
                    e.0.unbind();
                    break;
                }
            }
        });
        self.push_log(format!(
            "[负载] 初始化 {threads} 条连接（间隔 {init_ms}ms）…（{}:{}，{}）",
            cfg.host,
            cfg.port,
            match bind_mode {
                BindMode::Trx => "TRX",
                BindMode::Tx => "TX",
                BindMode::Rx => "RX",
            }
        ));
        true
    }

    /// 初始化间隔（毫秒），非法值按默认 10ms
    fn load_init_interval(&self) -> u64 {
        self.load_init_ms
            .trim()
            .parse::<u64>()
            .unwrap_or(10)
            .min(10_000)
    }

    /// 收取建连线程回传的会话句柄（每帧调用）
    fn poll_new_workers(&mut self) {
        let mut got = Vec::new();
        if let Some(rx) = &self.load_new_rx {
            while let Ok(handle) = rx.try_recv() {
                got.push(handle);
            }
        }
        for handle in got {
            self.load_workers.push(LoadWorker {
                handle,
                bound: false,
                sent: 0,
                next: Instant::now(),
            });
            self.load_init_pending = self.load_init_pending.saturating_sub(1);
        }
        if self.load_init_pending == 0 {
            self.load_new_rx = None;
        }
    }

    /// 断开已初始化的负载连接（unbind 后释放，保留测试结果）
    fn disconnect_load_workers(&mut self) {
        let n = self.load_workers.len();
        self.close_load_workers();
        if n > 0 {
            self.push_log(format!("[负载] 已断开 {n} 条连接"));
        }
    }

    /// 关闭全部负载测试连接
    fn close_load_workers(&mut self) {
        for w in &self.load_workers {
            w.handle.unbind();
        }
        self.load_workers.clear();
        self.load_ev_rx = None;
        self.load_new_rx = None;
        self.load_init_pending = 0;
        self.load_pending_start = false;
    }

    /// 处理负载连接事件（绑定状态、响应统计、断链）
    fn poll_load_events(&mut self) {
        let mut got = Vec::new();
        if let Some(rx) = &self.load_ev_rx {
            while let Ok(ev) = rx.try_recv() {
                got.push(ev);
            }
        }
        for ev in got {
            match ev {
                LoadEvent::Bound => {
                    // 事件不带编号，按到达顺序给最早未绑定的连接打标
                    if let Some(w) = self.load_workers.iter_mut().find(|w| !w.bound) {
                        w.bound = true;
                    }
                    if self.load_pending_start && self.load_workers_ready() {
                        self.begin_load();
                    }
                }
                LoadEvent::Resp { status } => {
                    // 测试结束后仍可能收到迟到响应，只要本轮统计窗口未重置就计入
                    if !self.load_collecting {
                        continue;
                    }
                    if status == 0 {
                        self.load_ok += 1;
                    } else if status == 0x58 {
                        // 限流错误单独统计，不计入失败
                        self.load_throttled += 1;
                    } else {
                        self.load_fail += 1;
                    }
                }
                LoadEvent::Down(msg) => {
                    self.push_log(format!("[负载] 连接断开: {msg}"));
                    self.stop_load("负载连接断开");
                    self.close_load_workers();
                }
                // 负载连接上的指令收发也计入日志卡片统计条
                LoadEvent::Sent(cmd) => {
                    *self.cmd_sent.entry(cmd).or_insert(0) += 1;
                }
                LoadEvent::Recv(cmd) => {
                    *self.cmd_recv.entry(cmd).or_insert(0) += 1;
                }
            }
        }
    }

    /// 多连接就绪后正式开始计时（连接建立可能耗时，故单独起点）
    fn begin_load(&mut self) {
        let threads = self.load_threads_num();
        let per_thread = self.load_per_thread_num();
        let interval = self.load_interval();
        let dst = self.dst.trim().to_string();
        self.reset_load();
        self.load_collecting = true;
        let now = Instant::now();
        for w in &mut self.load_workers {
            w.sent = 0;
            w.next = now;
        }
        self.load_start = Some(now);
        self.load_begin_at = Some(now_hms());
        self.load_start_sys = Some(std::time::SystemTime::now());
        self.load_end_at = None;
        self.load_last_send = None;
        self.load_next = Some(now);
        self.load_running = true;
        self.load_pending_start = false;
        self.push_log(format!(
            "[负载] 开始：{threads} 线程 × {per_thread} 条 = {} 条，间隔 {interval}ms（约 {:.0} 条/秒），目标 {dst}",
            self.load_total_num(),
            self.load_rate()
        ));
    }

    /// 负载测试页签：参数表单 + 进度统计 + 开始/停止
    fn load_test_form(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        ui.add_enabled_ui(!self.load_running, |ui| {
            // 配置项按行流动排布：放得下就同行，放不下自动换行
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);

                ui.horizontal(|ui| {
                    theme::caption(ui, "线程数");
                    ui.add(
                        text_edit(&mut self.load_threads)
                            .desired_width(56.0)
                            .hint_text("10"),
                    );
                });
                ui.horizontal(|ui| {
                    theme::caption(ui, "消息数/线程");
                    ui.add(
                        text_edit(&mut self.load_per_thread)
                            .desired_width(56.0)
                            .hint_text("10"),
                    );
                });
                ui.horizontal(|ui| {
                    theme::caption(ui, "消息间隔");
                    ui.add(
                        text_edit(&mut self.load_interval_ms)
                            .desired_width(56.0)
                            .hint_text("100"),
                    );
                    theme::caption(ui, "ms");
                });
                ui.horizontal(|ui| {
                    theme::caption(ui, "目标地址");
                    ui.add(
                        text_edit(&mut self.dst)
                            .desired_width(170.0)
                            .hint_text("639081000002"),
                    );
                    combo_sized(ui, "lt_dst_ton", "TON", &mut self.dst_ton, TONS, 96.0);
                    combo_sized(ui, "lt_dst_npi", "NPI", &mut self.dst_npi, NPIS, 110.0);
                });
                ui.horizontal(|ui| {
                    theme::caption(ui, "源地址");
                    ui.add(
                        text_edit(&mut self.src)
                            .desired_width(150.0)
                            .hint_text("留空使用默认"),
                    );
                });
                ui.horizontal(|ui| {
                    theme::caption(ui, "编码");
                    egui::ComboBox::from_id_salt("load_encoding")
                        .width(140.0)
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
                            ui.selectable_value(&mut self.encoding, EncodingMode::Ascii, "ASCII");
                            ui.selectable_value(&mut self.encoding, EncodingMode::Gsm7, "GSM-7");
                            ui.selectable_value(&mut self.encoding, EncodingMode::Ucs2, "UCS-2");
                        });
                });
            });

            ui.add_space(2.0);
            theme::caption(ui, "短信内容");
            ui.add_space(2.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.message)
                    .hint_text("负载测试发送的短信内容…")
                    .desired_rows(2)
                    .desired_width(ui.available_width())
                    .margin(egui::Margin::symmetric(10, 6)),
            );
        });

        // 连接方式与主操作：初始化连接在前，开始/停止紧随其后
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.add_enabled_ui(!self.load_running, |ui| {
                if ui
                    .checkbox(
                        &mut self.load_multi,
                        egui::RichText::new("每个线程独立连接")
                            .size(12.0)
                            .color(theme::TEXT_SECONDARY),
                    )
                    .changed()
                    && !self.load_multi
                {
                    // 切换回单连接时释放已建立的连接
                    self.close_load_workers();
                }
                // 初始化间隔：控制逐条建连（绑定）的节奏
                theme::caption(ui, "初始化间隔");
                ui.add_enabled(
                    self.load_init_pending == 0,
                    text_edit(&mut self.load_init_ms)
                        .desired_width(56.0)
                        .hint_text("10"),
                );
                theme::caption(ui, "ms");
            });
            // 初始化完成后按钮切换为「断开连接」，点击对已初始化连接执行 unbind
            let workers_ready = self.load_workers_ready();
            let init_label = if workers_ready {
                "断开连接"
            } else {
                "初始化连接"
            };
            if theme::button(
                ui,
                init_label,
                BtnKind::Secondary,
                96.0,
                self.load_multi && !self.load_running,
            )
            .clicked()
            {
                if workers_ready {
                    self.disconnect_load_workers();
                } else {
                    self.init_load_workers();
                }
            }
            if self.load_running {
                // 停止测试只结束发送，已初始化的连接保持绑定状态
                if theme::button(ui, "停止测试", BtnKind::Primary, 120.0, true).clicked() {
                    self.stop_load("手动停止");
                }
            } else {
                let can = self.load_threads_num() > 0
                    && self.load_per_thread_num() > 0
                    && self.load_interval() >= 1
                    && !self.message.is_empty()
                    && (self.load_multi || self.bound);
                if theme::button(ui, "开始测试", BtnKind::Primary, 120.0, can).clicked() {
                    self.start_load();
                }
                if self.load_has_data()
                    && theme::button(ui, "重置", BtnKind::Secondary, 80.0, true).clicked()
                {
                    // 重置只清空统计，不动连接状态
                    self.reset_load();
                }
            }
            theme::caption(
                ui,
                &format!(
                    "已连接 {}/{}",
                    self.load_bound_count(),
                    self.load_threads_num()
                ),
            );
        });

        // ---------- 测试结果 ----------
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            theme::title(ui, "测试结果");
        });

        let secs = self.load_elapsed();
        // 发送速率 = 实际发送数 / 发送耗时（首条到最后一条的发送窗口，不含等待响应）
        let answered = self.load_ok + self.load_fail + self.load_throttled;
        let send_secs = match (self.load_start, self.load_last_send) {
            (Some(s), Some(l)) => (l - s).as_secs_f64(),
            _ => 0.0,
        };
        let send_rate = if send_secs > 0.0 {
            self.load_sent as f64 / send_secs
        } else {
            0.0
        };
        // 响应速率 = 已响应数 / 响应耗时（开始到结束/停止的完整时长）
        let resp_rate = if secs > 0.0 {
            answered as f64 / secs
        } else {
            0.0
        };
        // 发送结束时间 = 开始墙钟时间 + 发送窗口时长
        let send_end_at = match (self.load_start_sys, self.load_start, self.load_last_send) {
            (Some(sys), Some(s), Some(l)) => Some(hms_of(sys + (l - s))),
            _ => None,
        };
        ui.add_space(2.0);
        // 结果指标单行排布，窗口变窄时自动换行
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            theme::stat(ui, &format!("{}", self.load_total_num()), "总消息数");
            theme::stat(ui, &format!("{}", self.load_sent), "实际发送");
            theme::stat(ui, &format!("{}", self.load_ok), "成功");
            theme::stat(ui, &format!("{}", self.load_fail), "失败");
            theme::stat(ui, &format!("{}", self.load_throttled), "限流错误");
            theme::stat(ui, &format!("{}", self.load_unanswered()), "未响应");
            theme::stat(
                ui,
                self.load_begin_at.as_deref().unwrap_or("--:--:--"),
                "开始时间",
            );
            theme::stat(
                ui,
                send_end_at.as_deref().unwrap_or("--:--:--"),
                "发送结束时间",
            );
            theme::stat(ui, &format!("{send_secs:.2}"), "发送耗时(秒)");
            theme::stat(
                ui,
                self.load_end_at.as_deref().unwrap_or("--:--:--"),
                "响应结束时间",
            );
            theme::stat(ui, &format!("{secs:.2}"), "响应耗时(秒)");
            theme::stat(ui, &format!("{send_rate:.2}"), "发送速率");
            theme::stat(ui, &format!("{resp_rate:.2}"), "响应速率");
        });
    }

    fn start_load(&mut self) {
        if !self.load_multi && (!self.bound || self.handle.is_none()) {
            self.push_log("[错误] 请先绑定会话再开始负载测试".into());
            return;
        }
        let threads = self.load_threads_num();
        let per_thread = self.load_per_thread_num();
        let interval = self.load_interval();
        if threads == 0 {
            self.push_log("[错误] 线程数需大于 0".into());
            return;
        }
        if per_thread == 0 {
            self.push_log("[错误] 消息数/线程需大于 0".into());
            return;
        }
        if interval == 0 {
            self.push_log("[错误] 消息间隔需大于等于 1ms".into());
            return;
        }
        let dst = self.dst.trim().to_string();
        if dst.is_empty() || dst.contains([',', '，', ';', '；']) {
            self.push_log("[错误] 负载测试仅支持单个目标地址".into());
            return;
        }
        if self.message.is_empty() {
            self.push_log("[错误] 短信内容为空".into());
            return;
        }
        if let Err(e) = codec::encode_message(&self.message, self.encoding) {
            self.push_log(format!("[错误] {e}"));
            return;
        }
        // 多连接：已就绪直接开始；否则先建连（或等待正在进行的建连），全部 Bound 后自动开始
        if self.load_multi {
            if self.load_workers_ready() {
                self.begin_load();
            } else if self.load_init_pending > 0 {
                self.load_pending_start = true;
                self.push_log("[负载] 等待连接建立…".into());
            } else if !self.load_pending_start && self.init_load_workers() {
                self.load_pending_start = true;
                self.push_log("[负载] 等待连接建立…".into());
            }
            return;
        }
        self.reset_load();
        self.load_collecting = true;
        let now = Instant::now();
        self.load_start = Some(now);
        self.load_begin_at = Some(now_hms());
        self.load_start_sys = Some(std::time::SystemTime::now());
        self.load_end_at = None;
        self.load_last_send = None;
        self.load_next = Some(now);
        self.load_running = true;
        self.push_log(format!(
            "[负载] 开始：{threads} 线程 × {per_thread} 条 = {} 条，间隔 {interval}ms（约 {:.0} 条/秒），目标 {dst}",
            self.load_total_num(),
            self.load_rate()
        ));
    }

    fn stop_load(&mut self, reason: &str) {
        if !self.load_running {
            return;
        }
        let secs = self.close_load_timer();
        self.load_seqs.clear();
        self.push_log(format!(
            "[负载] 停止（{reason}）：已发 {}，成功 {}，失败 {}，限流错误 {}，未响应 {}，响应耗时 {secs:.2}s",
            self.load_sent,
            self.load_ok,
            self.load_fail,
            self.load_throttled,
            self.load_unanswered()
        ));
    }

    /// 按线程数/间隔驱动负载测试发送，每帧调用
    fn tick_load(&mut self) {
        if !self.load_running {
            return;
        }
        // 多连接：每条会话独立节奏
        if self.load_multi {
            self.tick_load_multi();
            return;
        }
        if !self.bound {
            self.stop_load("会话已断开");
            return;
        }
        let Some(handle) = self.handle.clone() else {
            self.stop_load("会话已断开");
            return;
        };
        let threads = self.load_threads_num();
        let total = self.load_total_num();
        let interval = self.load_interval();
        if threads == 0 || total == 0 || interval == 0 {
            self.stop_load("参数无效");
            return;
        }

        // 已全部发出：等待响应到齐；从"最后一条发出时刻"起算宽限期（发送耗时受帧率影响，不能用理论值）
        if self.load_sent >= total {
            if self.load_seqs.is_empty() {
                self.finish_load();
            } else if self
                .load_last_send
                .is_some_and(|t| t.elapsed().as_secs_f64() > RESP_GRACE_SECS)
            {
                self.stop_load("等待响应超时");
            }
            return;
        }

        let (data_coding, payload) = match codec::encode_message(&self.message, self.encoding) {
            Ok(v) => v,
            Err(e) => {
                self.stop_load(&format!("编码失败: {e}"));
                return;
            }
        };
        // 单连接下按"间隔 / 线程数"交错发送，模拟多线程节奏
        let step = Duration::from_secs_f64(interval as f64 / threads as f64 / 1000.0);
        let now = Instant::now();
        let mut burst = 0usize;
        while self.load_sent < total {
            // 并发窗口已满：等响应回来后再继续，避免无限堆积
            if self.load_seqs.len() >= threads {
                break;
            }
            let due = self.load_next.unwrap_or(now);
            if due > now {
                break;
            }
            let seq = handle.submit(codec::SubmitSm {
                src_ton: self.src_ton,
                src_npi: self.src_npi,
                src: self.src.trim().to_string(),
                dst_ton: self.dst_ton,
                dst_npi: self.dst_npi,
                dst: self.dst.trim().to_string(),
                esm_class: 0,
                registered_delivery: 0,
                data_coding,
                payload: payload.clone(),
            });
            self.load_seqs.insert(seq);
            self.load_sent += 1;
            self.load_last_send = Some(now);
            self.load_next = Some(due + step);
            burst += 1;
            if burst >= 200 {
                break;
            }
        }
    }

    /// 多连接模式：每条会话按自己的节奏发送（每帧每条最多补 1 条）
    fn tick_load_multi(&mut self) {
        let threads = self.load_threads_num();
        let per_thread = self.load_per_thread_num();
        let total = self.load_total_num();
        let interval = self.load_interval();
        if threads == 0 || per_thread == 0 || total == 0 || interval == 0 {
            self.stop_load("参数无效");
            self.close_load_workers();
            return;
        }
        if !self.load_workers_ready() {
            self.stop_load("连接未就绪");
            self.close_load_workers();
            return;
        }
        let answered = self.load_ok + self.load_fail + self.load_throttled;
        // 全部发出且响应到齐 -> 汇总
        if self.load_sent >= total && answered >= total {
            self.finish_load();
            return;
        }
        // 已发完：等待残余响应，从"最后一条发出时刻"起算宽限期（保留连接，迟到响应仍可计入）
        if self.load_sent >= total {
            if self
                .load_last_send
                .is_some_and(|t| t.elapsed().as_secs_f64() > RESP_GRACE_SECS)
            {
                self.stop_load("等待响应超时");
            }
            return;
        }

        let (data_coding, payload) = match codec::encode_message(&self.message, self.encoding) {
            Ok(v) => v,
            Err(e) => {
                self.stop_load(&format!("编码失败: {e}"));
                self.close_load_workers();
                return;
            }
        };
        let src = self.src.trim().to_string();
        let dst = self.dst.trim().to_string();
        let step = Duration::from_millis(interval as u64);
        let now = Instant::now();
        let src_ton = self.src_ton;
        let src_npi = self.src_npi;
        let dst_ton = self.dst_ton;
        let dst_npi = self.dst_npi;
        let mut burst = 0usize;
        let workers = &mut self.load_workers;
        for w in workers.iter_mut() {
            if burst >= 200 || self.load_sent >= total {
                break;
            }
            // 该连接已完成配额，或还没到自己的发送时刻
            if w.sent >= per_thread || now < w.next {
                continue;
            }
            w.handle.submit(codec::SubmitSm {
                src_ton,
                src_npi,
                src: src.clone(),
                dst_ton,
                dst_npi,
                dst: dst.clone(),
                esm_class: 0,
                registered_delivery: 0,
                data_coding,
                payload: payload.clone(),
            });
            w.sent += 1;
            w.next += step;
            self.load_sent += 1;
            self.load_last_send = Some(now);
            burst += 1;
        }
    }

    fn finish_load(&mut self) {
        let secs = self.close_load_timer();
        let total = self.load_total_num();
        let answered = self.load_ok + self.load_fail + self.load_throttled;
        let send_secs = match (self.load_start, self.load_last_send) {
            (Some(s), Some(l)) => (l - s).as_secs_f64(),
            _ => 0.0,
        };
        let send_rate = if send_secs > 0.0 {
            self.load_sent as f64 / send_secs
        } else {
            0.0
        };
        let resp_rate = if secs > 0.0 {
            answered as f64 / secs
        } else {
            0.0
        };
        self.push_log(format!(
            "[负载] 完成：计划 {total} 条 / 已发 {}，成功 {}，失败 {}，限流错误 {}，未响应 {}，响应耗时 {secs:.2}s（发送耗时 {send_secs:.2}s），发送速率 {send_rate:.2} 条/秒，响应速率 {resp_rate:.2} 条/秒",
            self.load_sent,
            self.load_ok,
            self.load_fail,
            self.load_throttled,
            self.load_unanswered()
        ));
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll();
        self.poll_new_workers();
        self.poll_load_events();
        self.tick_load();
        // 负载测试进行中、等待连接就绪、仍在建连，或结束后还有未响应时持续刷新
        let waiting_late = self.load_collecting
            && self.load_unanswered() > 0
            && self
                .load_end
                .is_some_and(|e| e.elapsed().as_secs_f64() < RESP_GRACE_SECS);
        if self.load_running || self.load_pending_start || self.load_init_pending > 0 || waiting_late {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        // 外网 IP 探测中，定时重绘以尽快显示结果
        if self.wan_rx.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }

        let avail_w = ui.available_width();
        let avail_rect = ui.available_rect_before_wrap();
        // 响应式：窄窗口收窄左栏，保底主工作区可用宽度
        let left_w = if avail_w < 900.0 { 272.0 } else { 300.0 };

        // 折叠/展开：手动折叠后靠悬停临时展开；热区留 6px 滞回避免边缘抖动
        let expanded_before = self.sidebar_pinned || self.sidebar_hover;
        let zone_w = if expanded_before {
            left_w
        } else {
            RAIL_W + 6.0
        };
        let zone =
            egui::Rect::from_min_size(avail_rect.min, egui::vec2(zone_w, avail_rect.height()));
        self.sidebar_hover = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| zone.contains(p));
        let expanded = self.sidebar_pinned || self.sidebar_hover;

        let left_actual = if expanded { left_w } else { RAIL_W };
        let right_w = (avail_w - left_actual - theme::GAP).max(320.0);

        // 双栏：左 = 会话配置（低频，可折叠），右 = 主工作区（高频，占满剩余）
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if expanded {
                self.connection_card(ui, left_w);
            } else {
                self.sidebar_rail(ui, RAIL_W, avail_rect.height());
            }
            ui.add_space(theme::GAP);
            ui.vertical(|ui| {
                ui.set_width(right_w);
                self.commands_card(ui);
                ui.add_space(theme::GAP);
                self.log_card(ui);
            });
        });
    }

    /// 折叠态窄条：展开按钮 + 状态圆点 + 竖排标题
    fn sidebar_rail(&mut self, ui: &mut egui::Ui, width: f32, height: f32) {
        theme::card_with_pad(8).show(ui, |ui| {
            let inner_w = width - 2.0 * 8.0 - 2.0;
            ui.set_width(inner_w);
            ui.set_height((height - 2.0 * 8.0 - 2.0).max(0.0));
            // Frame 内容继承父级 horizontal 布局，需显式切回纵向
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    if theme::button(ui, "»", BtnKind::Ghost, 26.0, true)
                        .on_hover_text("展开连接配置")
                        .clicked()
                    {
                        self.sidebar_pinned = true;
                    }
                    ui.add_space(6.0);

                    let dot = if self.bound {
                        theme::OK
                    } else if self.connecting {
                        theme::WARN
                    } else {
                        theme::DANGER
                    };
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.0, dot);
                    ui.add_space(6.0);

                    ui.spacing_mut().item_spacing.y = 2.0;
                    for ch in ["连", "接", "配", "置"] {
                        ui.label(egui::RichText::new(ch).size(11.0).color(theme::MUTED));
                    }
                });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(match self.bind_mode {
                            BindMode::Trx => "TRX",
                            BindMode::Tx => "TX",
                            BindMode::Rx => "RX",
                        })
                        .size(10.0)
                        .color(theme::MUTED),
                    );
                });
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
                let locked = self.bound || self.connecting;
                let mut collapsing = false;

                // 固定头部：标题 + 锁定标记 + 收起按钮（不随表单滚动）
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    theme::title(ui, "连接配置");
                    if locked {
                        theme::chip(ui, "已锁定");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(ui, "«", BtnKind::Ghost, 0.0, true)
                            .on_hover_text("收起连接配置")
                            .clicked()
                        {
                            collapsing = true;
                        }
                    });
                });
                if collapsing {
                    self.sidebar_pinned = false;
                    self.sidebar_hover = false;
                }
                ui.add_space(4.0);

                let scroll_h = (ui.available_height() - 2.0).max(0.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(scroll_h)
                    .show(ui, |ui| {
                        let fw = ui.available_width();

                        // 绑定/连接中锁定全部配置，断开连接后才能修改
                        ui.scope(|ui| {
                            if locked {
                                let v = ui.visuals_mut();
                                v.widgets.noninteractive.bg_fill = theme::SURFACE_SOFT;
                                v.widgets.noninteractive.weak_bg_fill = theme::SURFACE_SOFT;
                                v.widgets.noninteractive.bg_stroke =
                                    egui::Stroke::new(1.0, theme::BORDER);
                                v.widgets.noninteractive.fg_stroke =
                                    egui::Stroke::new(1.0, theme::MUTED);
                            }
                            ui.add_enabled_ui(!locked, |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                // 绑定成功后隐藏各配置项标题，断开后恢复
                                let hide_labels = self.bound;
                                let label_of =
                                    |name: &'static str| if hide_labels { "" } else { name };

                                if theme::field(
                                    ui,
                                    label_of("Host"),
                                    &mut self.host,
                                    "smsc.example.com",
                                    false,
                                    fw,
                                )
                                .lost_focus()
                                {
                                    self.dirty = true;
                                }
                                ui.add_space(4.0);

                                let col = (fw - 10.0) / 2.0;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if theme::field(
                                        ui,
                                        label_of("Port"),
                                        &mut self.port,
                                        "2775",
                                        false,
                                        col,
                                    )
                                    .lost_focus()
                                    {
                                        self.dirty = true;
                                    }
                                    ui.vertical(|ui| {
                                        if !hide_labels {
                                            theme::label(ui, "版本");
                                            ui.add_space(4.0);
                                        }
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

                                if theme::field(
                                    ui,
                                    label_of("System ID"),
                                    &mut self.system_id,
                                    "system_id",
                                    false,
                                    fw,
                                )
                                .lost_focus()
                                {
                                    self.dirty = true;
                                }
                                ui.add_space(4.0);

                                if theme::field(
                                    ui,
                                    label_of("Password"),
                                    &mut self.password,
                                    "仅存内存",
                                    true,
                                    fw,
                                )
                                .lost_focus()
                                {
                                    self.dirty = true;
                                }
                                ui.add_space(4.0);

                                if theme::field(
                                    ui,
                                    label_of("System Type"),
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
                                let selected =
                                    modes.iter().position(|m| *m == self.bind_mode).unwrap_or(0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if !hide_labels {
                                        theme::label(ui, "绑定模式");
                                    }
                                    if let Some(i) = theme::tabs(ui, &names, selected) {
                                        self.bind_mode = modes[i];
                                        self.dirty = true;
                                    }
                                });
                            });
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
                            {
                                self.disconnect();
                            }
                        });

                        ui.add_space(10.0);
                        theme::caption(
                            ui,
                            if locked {
                                "会话已绑定 · 断开连接后可修改配置"
                            } else {
                                "配置变更自动保存 · 密码仅存内存"
                            },
                        );
                    });

                // 悬停临时展开时，点击面板内任意位置即固定展开：
                // 避免鼠标移开去输入时面板突然收起
                if !self.sidebar_pinned
                    && !collapsing
                    && ui.ui_contains_pointer()
                    && ui.input(|i| i.pointer.any_pressed())
                {
                    self.sidebar_pinned = true;
                }
            });
        });
    }

    /// 右栏上部：命令页签 + 参数表单 + 内容编辑 + 发送
    fn commands_card(&mut self, ui: &mut egui::Ui) {
        // 窗口较矮时压缩输入框行数，保证日志区仍有可用高度
        let compact = ui.available_height() < 560.0;

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;

            ui.horizontal(|ui| {
                // 顶层页签：消息发送 / 负载测试
                let main = if self.show_load_test { 1 } else { 0 };
                if let Some(i) = theme::tabs(ui, &["消息发送", "负载测试"], main) {
                    self.show_load_test = i == 1;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.show_load_test && self.cmd_sel != CmdSel::SubmitSm {
                        theme::caption(ui, self.cmd_sel.hint());
                    }
                });
            });
            ui.add_space(4.0);

            // 负载测试与消息发送同级：命中后只渲染负载测试表单
            if self.show_load_test {
                self.load_test_form(ui);
                return;
            }

            let all = CmdSel::all();
            let labels: Vec<&str> = all.iter().map(|c| c.label()).collect();
            let selected = all.iter().position(|c| *c == self.cmd_sel).unwrap_or(0);
            if let Some(i) = theme::tabs(ui, &labels, selected) {
                self.cmd_sel = all[i];
            }
            ui.add_space(6.0);

            let sel = self.cmd_sel;

            egui::Grid::new("cmd_form")
                .num_columns(2)
                .spacing([8.0, 4.0])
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
                            // DataSM 只携带单个 destination_addr
                            let hint = if sel == CmdSel::DataSm {
                                "单个目标地址"
                            } else {
                                "多个地址用逗号分隔"
                            };
                            let e = ui.add(
                                text_edit(&mut self.dst)
                                    .desired_width(170.0)
                                    .hint_text(hint),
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
                ui.add_space(2.0);
                // 标签行右侧放示例，省出一行高度给日志区
                ui.horizontal(|ui| {
                    theme::label(ui, "短信内容");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if theme::button(ui, "清空", BtnKind::Ghost, 0.0, !self.message.is_empty())
                            .clicked()
                        {
                            self.message.clear();
                        }
                        // 分段示例只对 SubmitSM 有意义（data_sm/replace_sm 不做 UDH 分段）
                        if sel == CmdSel::SubmitSm {
                            if theme::button(ui, "UCS-2 · 3 段", BtnKind::Ghost, 0.0, true).clicked()
                            {
                                self.message = "中文测试短信，".repeat(28);
                            }
                            if theme::button(ui, "GSM · 3 段", BtnKind::Ghost, 0.0, true).clicked() {
                                self.message = format!("{}END", "abc123 ".repeat(50));
                            }
                        }
                        if theme::button(ui, "UCS-2 · 1 段", BtnKind::Ghost, 0.0, true).clicked()
                        {
                            self.message = "你好，世界！这是一条 UCS-2 单段测试短信。".into();
                        }
                        if theme::button(ui, "GSM · 1 段", BtnKind::Ghost, 0.0, true).clicked() {
                            self.message = "Hello, world! This is a GSM-7 single part SMS.".into();
                        }
                        theme::caption(ui, "示例");
                    });
                });
                ui.add(
                    egui::TextEdit::multiline(&mut self.message)
                        .hint_text("输入短信内容…")
                        .desired_rows(if compact { 2 } else { 3 })
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(10, 8)),
                );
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

            // 底部：左侧实时统计 + 右侧主操作按钮
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if sel == CmdSel::SubmitSm {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    match codec::build_message_parts(&self.message, self.encoding, self.udh_ref) {
                        Ok(parts) if !parts.is_empty() => {
                            let bits: usize = parts.iter().map(|p| p.payload.len() * 8).sum();
                            let charset = charset_name(parts[0].data_coding);
                            theme::stat(ui, &format!("{} 段", parts.len()), "分段");
                            theme::stat(
                                ui,
                                &format!("{} 字符", self.message.chars().count()),
                                &format!("{bits} bit"),
                            );
                            theme::stat(ui, charset, "字符集");
                        }
                        Ok(_) => {
                            theme::caption(ui, "输入内容后显示分段统计");
                        }
                        Err(e) => {
                            ui.label(egui::RichText::new(e).size(11.0).color(theme::DANGER_TEXT));
                        }
                    }
                } else if sel == CmdSel::DataSm {
                    // DataSM 单条提交，内容整体写入 message_payload TLV
                    ui.spacing_mut().item_spacing.x = 10.0;
                    match codec::encode_message(&self.message, self.encoding) {
                        Ok((data_coding, payload)) => {
                            theme::stat(ui, "1 条", "提交");
                            theme::stat(
                                ui,
                                &format!("{} 字符", self.message.chars().count()),
                                &format!("{} 字节", payload.len()),
                            );
                            theme::stat(ui, charset_name(data_coding), "message_payload");
                        }
                        Err(e) => {
                            ui.label(egui::RichText::new(e).size(11.0).color(theme::DANGER_TEXT));
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if sel == CmdSel::SubmitSm {
                        "发送短信"
                    } else {
                        "执行命令"
                    };
                    // submit/query/cancel/replace 仅限 BOUND_TX / BOUND_TRX；data_sm 允许 RX
                    let rx_only = self.bind_mode == BindMode::Rx && sel != CmdSel::DataSm;
                    let action =
                        theme::button(ui, label, BtnKind::Primary, 120.0, self.bound && !rx_only);
                    if action.clicked() {
                        if sel == CmdSel::SubmitSm {
                            self.submit();
                        } else {
                            self.send_other();
                        }
                    }
                    if !self.bound {
                        action.on_hover_text("请先绑定会话");
                    } else if rx_only {
                        action.on_hover_text("RX 绑定仅接收，请以 TX/TRX 重新绑定");
                    }
                });
            });
        });
    }

    /// 右栏下部：日志控制台
    fn log_card(&mut self, ui: &mut egui::Ui) {
        let total_h = ui.available_height();
        // 高度自适应：精确吃掉剩余空间，避免窗口缩小时卡片被裁切
        let inner_h = (total_h - 2.0 * theme::CARD_PAD as f32 - 2.0).max(40.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let content_w = ui.available_width();

            // 固定内容高度，内部再用 available_height 分配控制台，避免卡片被内容撑破
            ui.allocate_ui_with_layout(
                egui::vec2(content_w, inner_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        theme::title(ui, "日志");
                        theme::chip(ui, &format!("{} 条", self.log.len()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::button(ui, "清空", BtnKind::Ghost, 0.0, !self.log.is_empty())
                                .clicked()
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
                    ui.add_space(2.0);

                    // 按指令的收发统计条（紧凑小胶囊，顺序固定）
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        for (name, sent_cmd, recv_cmd) in CMD_STATS {
                            let sent = sent_cmd
                                .and_then(|c| self.cmd_sent.get(&c).copied())
                                .unwrap_or(0);
                            let recv = self.cmd_recv.get(recv_cmd).copied().unwrap_or(0);
                            cmd_stat_pill(ui, name, sent, recv);
                        }
                    });
                    ui.add_space(3.0);

                    let console_h = (ui.available_height() - 2.0).max(24.0);
                    let body_h = (console_h - 16.0).max(8.0);
                    egui::Frame::new()
                        .fill(theme::LOG_BG)
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            // 用内容最小高度锁定滚动区尺寸，并禁止横向收缩，
                            // 确保控制台恰好填满卡片宽度（否则会缩到日志文本宽度）
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .stick_to_bottom(true)
                                .max_height(body_h)
                                .show(ui, |ui| {
                                    ui.set_min_height(body_h);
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
                                            ui.add(
                                                egui::Label::new(log_job(entry)).wrap(),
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
                },
            );
        });
    }

    /// 标记配置有改动待保存（由 app 层读取并落盘）
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

fn combo(ui: &mut egui::Ui, salt: &str, label: &str, value: &mut u8, options: &[(u8, &str)]) {
    combo_sized(ui, salt, label, value, options, 88.0);
}

/// 指定宽度的 TON/NPI 下拉，便于表单各行宽度对齐
fn combo_sized(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    value: &mut u8,
    options: &[(u8, &str)],
    width: f32,
) {
    let text = options
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, n)| *n)
        .unwrap_or("?");
    egui::ComboBox::from_id_salt(salt)
        .selected_text(format!("{label}: {text}"))
        .width(width)
        .show_ui(ui, |ui| {
            for (v, name) in options {
                ui.selectable_value(value, *v, *name);
            }
        });
}
