//! SMPP v3.4 最小编解码：仅覆盖本工具所需 PDU（bind/enquire/submit/deliver/unbind）。

pub const BIND_RECEIVER: u32 = 0x0000_0001;
pub const BIND_RECEIVER_RESP: u32 = 0x8000_0001;
pub const BIND_TRANSMITTER: u32 = 0x0000_0002;
pub const BIND_TRANSMITTER_RESP: u32 = 0x8000_0002;
pub const BIND_TRANSCEIVER: u32 = 0x0000_0009;
pub const BIND_TRANSCEIVER_RESP: u32 = 0x8000_0009;
pub const QUERY_SM: u32 = 0x0000_0003;
pub const QUERY_SM_RESP: u32 = 0x8000_0003;
pub const REPLACE_SM: u32 = 0x0000_0007;
pub const REPLACE_SM_RESP: u32 = 0x8000_0007;
pub const CANCEL_SM: u32 = 0x0000_0008;
pub const CANCEL_SM_RESP: u32 = 0x8000_0008;
pub const DATA_SM: u32 = 0x0000_0103;
pub const DATA_SM_RESP: u32 = 0x8000_0103;
pub const UNBIND: u32 = 0x0000_0006;
pub const UNBIND_RESP: u32 = 0x8000_0006;
pub const ENQUIRE_LINK: u32 = 0x0000_0015;
pub const ENQUIRE_LINK_RESP: u32 = 0x8000_0015;
pub const SUBMIT_SM: u32 = 0x0000_0004;
pub const SUBMIT_SM_RESP: u32 = 0x8000_0004;
pub const SUBMIT_MULTI: u32 = 0x0000_0021;
pub const SUBMIT_MULTI_RESP: u32 = 0x8000_0021;
pub const BROADCAST_SM: u32 = 0x0000_0111;
pub const BROADCAST_SM_RESP: u32 = 0x8000_0111;
pub const DELIVER_SM: u32 = 0x0000_0005;
pub const DELIVER_SM_RESP: u32 = 0x8000_0005;

/// TLV 标签：长短信内容
pub const TAG_MESSAGE_PAYLOAD: u16 = 0x0424;
/// TLV 标签：SubmitMultiResp 未成功地址
pub const TAG_UNSUCCESS_SME: u16 = 0x0211;
/// TLV 标签：广播区域标识（BroadcastSM）
pub const TAG_BROADCAST_AREA_IDENTIFIER: u16 = 0x0381;
/// TLV 标签：广播内容类型（BroadcastSM）
pub const TAG_BROADCAST_CONTENT_TYPE: u16 = 0x0380;

/// esm_class：UDH 指示位（长短信分段）
pub const ESM_UDHI: u8 = 0x40;

/// SMPP 协议版本（bind PDU 的 interface_version 字段）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum SmppVersion {
    #[default]
    V34,
    V5,
}

impl SmppVersion {
    pub fn interface_version(self) -> u8 {
        match self {
            SmppVersion::V34 => 0x34,
            SmppVersion::V5 => 0x50,
        }
    }
}

/// 短信内容编码方式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingMode {
    /// GSM-7 优先（不支持字符自动转 UCS2）
    Auto,
    Ascii,
    /// 严格 GSM-7：包含不支持字符时报错
    Gsm7,
    Ucs2,
}

// ---------- GSM-7 (GSM 03.38) ----------

/// GSM 03.38 基本字符集（按 septet 序；0x1B 为扩展转义占位）
const GSM7_BASIC: &str = "@\u{00A3}$\u{00A5}\u{00E8}\u{00E9}\u{00F9}\u{00EC}\u{00F2}\u{00C7}\n\u{00D8}\u{00F8}\r\u{00C5}\u{00E5}\u{0394}_\u{03A6}\u{0393}\u{039B}\u{03A9}\u{03A0}\u{03A8}\u{03A3}\u{0398}\u{039E}\u{1B}\u{00C6}\u{00E6}\u{00DF}\u{00C9} !\"#\u{00A4}%&'()*+,-./0123456789:;<=>?\u{00A1}ABCDEFGHIJKLMNOPQRSTUVWXYZ\u{00C4}\u{00D6}\u{00D1}\u{00DC}\u{00A7}\u{00BF}abcdefghijklmnopqrstuvwxyz\u{00E4}\u{00F6}\u{00F1}\u{00FC}\u{00E0}";

/// GSM 03.38 扩展字符集（前缀 0x1B）
const GSM7_EXT: &[(char, u8)] = &[
    ('\u{000C}', 0x0A),
    ('^', 0x14),
    ('{', 0x28),
    ('}', 0x29),
    ('\\', 0x2F),
    ('[', 0x3C),
    ('~', 0x3D),
    (']', 0x3E),
    ('|', 0x40),
    ('\u{20AC}', 0x65),
];

/// 字符 -> (是否扩展字符, septet 编码)
fn gsm7_char(c: char) -> Option<(bool, u8)> {
    if let Some(i) = GSM7_BASIC.chars().position(|x| x == c) {
        return Some((false, i as u8));
    }
    GSM7_EXT
        .iter()
        .find(|(ch, _)| *ch == c)
        .map(|(_, code)| (true, *code))
}

/// 文本 -> septet 编码序列（扩展字符占 2 个 septet）。不支持字符返回 None。
fn gsm7_codes(text: &str) -> Option<Vec<u8>> {
    let mut codes = Vec::with_capacity(text.len());
    for ch in text.chars() {
        match gsm7_char(ch) {
            Some((false, code)) => codes.push(code),
            Some((true, code)) => {
                codes.push(0x1B);
                codes.push(code);
            }
            None => return None,
        }
    }
    Some(codes)
}

/// 按 7-bit 打包。start_septets 为起始 septet 偏移（长短信 UDH 场景为 6）。
fn pack_codes(codes: &[u8], start_septets: usize, out: &mut Vec<u8>) {
    let total_bits = (start_septets + codes.len()) * 7;
    let nbytes = total_bits.div_ceil(8);
    out.resize(nbytes.max(out.len()), 0);
    for (idx, &code) in codes.iter().enumerate() {
        let bit = (start_septets + idx) * 7;
        let s = bit % 8;
        let val = (code as u16) << s;
        out[bit / 8] |= val as u8;
        // 仅当 septet 跨越字节边界（s>1）时才写入下一字节；
        // s<=1 时 val 完整落在当前字节内，越界写会 panic（如 8 字符 GSM-7 文本）
        if s > 1 {
            out[bit / 8 + 1] |= (val >> 8) as u8;
        }
    }
}

/// 按 septet 预算切分，不切断扩展字符对 (0x1B + code)
fn split_gsm7(codes: &[u8], budget: usize) -> Vec<&[u8]> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut used = 0usize;
    let mut i = 0usize;
    while i < codes.len() {
        let pair = codes[i] == 0x1B && i + 1 < codes.len();
        let cost = if pair { 2 } else { 1 };
        if used + cost > budget && i > start {
            parts.push(&codes[start..i]);
            start = i;
            used = 0;
            continue;
        }
        used += cost;
        i += if pair { 2 } else { 1 };
    }
    if start < codes.len() {
        parts.push(&codes[start..]);
    }
    parts
}

const GSM7_SINGLE_SEPTETS: usize = 160;
const GSM7_PART_SEPTETS: usize = 153;
const UCS2_SINGLE_CHARS: usize = 70;
const UCS2_PART_CHARS: usize = 67;

/// 一条待发送的短信分段
#[derive(Debug, Clone, PartialEq)]
pub struct SmsPart {
    pub esm_class: u8,
    pub data_coding: u8,
    pub payload: Vec<u8>,
}

fn gsm7_parts(codes: &[u8], udh_ref: u8) -> Vec<SmsPart> {
    if codes.len() <= GSM7_SINGLE_SEPTETS {
        let mut payload = Vec::new();
        pack_codes(codes, 0, &mut payload);
        return vec![SmsPart { esm_class: 0, data_coding: 0, payload }];
    }
    let segs = split_gsm7(codes, GSM7_PART_SEPTETS);
    let total = segs.len() as u8;
    segs.iter()
        .enumerate()
        .map(|(i, seg)| {
            let mut payload = Vec::new();
            payload.extend_from_slice(&[0x00, 0x03, udh_ref, total, (i + 1) as u8]);
            pack_codes(seg, 6, &mut payload); // 5 字节 UDH 占 6 个 septet（含填充位）
            SmsPart { esm_class: ESM_UDHI, data_coding: 0, payload }
        })
        .collect()
}

fn ucs2_parts(text: &str, udh_ref: u8) -> Vec<SmsPart> {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= UCS2_SINGLE_CHARS {
        return vec![SmsPart { esm_class: 0, data_coding: 8, payload: to_ucs2(text) }];
    }
    units
        .chunks(UCS2_PART_CHARS)
        .enumerate()
        .map(|(i, chunk)| {
            let mut payload = vec![0x00, 0x03, udh_ref, units.chunks(UCS2_PART_CHARS).count() as u8, (i + 1) as u8];
            for u in chunk {
                payload.extend_from_slice(&u.to_be_bytes());
            }
            SmsPart { esm_class: ESM_UDHI, data_coding: 8, payload }
        })
        .collect()
}

/// 文本 -> 发送分段。GSM-7 严格模式下不支持字符报错。
pub fn build_message_parts(text: &str, mode: EncodingMode, udh_ref: u8) -> Result<Vec<SmsPart>, String> {
    match mode {
        EncodingMode::Ascii => Ok(vec![SmsPart {
            esm_class: 0,
            data_coding: 0,
            payload: text.as_bytes().to_vec(),
        }]),
        EncodingMode::Ucs2 => Ok(ucs2_parts(text, udh_ref)),
        EncodingMode::Gsm7 => {
            let codes = gsm7_codes(text).ok_or_else(|| "包含 GSM-7 字符集不支持的字符".to_string())?;
            Ok(gsm7_parts(&codes, udh_ref))
        }
        EncodingMode::Auto => match gsm7_codes(text) {
            Some(codes) => Ok(gsm7_parts(&codes, udh_ref)),
            None => Ok(ucs2_parts(text, udh_ref)),
        },
    }
}

/// 文本 -> (data_coding, 字节)。ASCII 直接裸字节（data_coding=0），其余 UTF-16BE（data_coding=8）。
/// Auto/Gsm7 优先 GSM-7 打包；Gsm7 严格模式下不支持字符返回错误。
pub fn encode_message(text: &str, mode: EncodingMode) -> Result<(u8, Vec<u8>), String> {
    match mode {
        EncodingMode::Auto | EncodingMode::Gsm7 => match gsm7_codes(text) {
            Some(codes) => {
                let mut packed = Vec::new();
                pack_codes(&codes, 0, &mut packed);
                Ok((0, packed))
            }
            None if mode == EncodingMode::Auto => Ok((8, to_ucs2(text))),
            None => Err("包含 GSM-7 字符集不支持的字符".into()),
        },
        EncodingMode::Ascii => Ok((0, text.as_bytes().to_vec())),
        EncodingMode::Ucs2 => Ok((8, to_ucs2(text))),
    }
}

/// 常见 command_status 说明（标准段 0x00-0x1C 与限流；0x60-0x7F 为规范保留的厂商扩展区间）
pub fn status_desc(status: u32) -> &'static str {
    match status {
        0x00 => "成功",
        0x01 => "消息长度非法",
        0x02 => "命令长度非法",
        0x03 => "命令 ID 非法",
        0x04 => "bind 状态不允许该操作",
        0x05 => "协议标志非法",
        0x06 => "注册回执标志非法",
        0x07 => "源地址非法",
        0x08 => "目标地址非法",
        0x09 => "message_id 非法",
        0x0A => "bind 失败",
        0x0B => "密码非法",
        0x0C => "System ID 非法",
        0x0D => "取消失败",
        0x0E => "替换失败",
        0x0F => "消息队列满",
        0x10 => "服务类型非法",
        0x11 => "目标数量非法",
        0x12 => "分发列表名非法",
        0x13 => "目标标志非法",
        0x14 => "提交替换非法",
        0x15 => "esm_class 非法",
        0x16 => "bind 标志冲突",
        0x17 => "源地址 TON 非法",
        0x18 => "源地址 NPI 非法",
        0x19 => "目标地址 TON 非法",
        0x1A => "目标地址 NPI 非法",
        0x1B => "数据编码方案非法",
        0x1C => "优先级标志非法",
        0x58 => "限流",
        _ => "厂商自定义扩展码，含义需咨询服务方",
    }
}

/// 字节 -> 文本（接收 DeliverSM 用）。UCS2 按 UTF-16BE 解码，其余按 UTF-8 宽松解码。
pub fn decode_message(data_coding: u8, bytes: &[u8]) -> String {
    if data_coding == 8 {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_be_bytes(*p))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn to_ucs2(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    out
}

fn pdu(command_id: u32, status: u32, seq: u32, mut body: Vec<u8>) -> Vec<u8> {
    let len = (16 + body.len()) as u32;
    let mut out = Vec::with_capacity(len as usize);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&command_id.to_be_bytes());
    out.extend_from_slice(&status.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.append(&mut body);
    out
}

fn put_coctet(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

// ---------- 编码 ----------

/// bind_transmitter / bind_receiver / bind_transceiver，body 布局相同
pub fn encode_bind(
    command_id: u32,
    seq: u32,
    system_id: &str,
    password: &str,
    system_type: &str,
    version: SmppVersion,
) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, system_id);
    put_coctet(&mut b, password);
    put_coctet(&mut b, system_type);
    b.push(version.interface_version());
    b.push(0); // addr_ton
    b.push(0); // addr_npi
    put_coctet(&mut b, ""); // address_range
    pdu(command_id, 0, seq, b)
}

pub fn encode_enquire_link(seq: u32) -> Vec<u8> {
    pdu(ENQUIRE_LINK, 0, seq, Vec::new())
}

pub fn encode_unbind(seq: u32) -> Vec<u8> {
    pdu(UNBIND, 0, seq, Vec::new())
}

pub fn encode_enquire_link_resp(seq: u32) -> Vec<u8> {
    pdu(ENQUIRE_LINK_RESP, 0, seq, Vec::new())
}

pub fn encode_unbind_resp(seq: u32) -> Vec<u8> {
    pdu(UNBIND_RESP, 0, seq, Vec::new())
}

pub fn encode_deliver_sm_resp(seq: u32, status: u32, message_id: &str) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, message_id);
    pdu(DELIVER_SM_RESP, status, seq, b)
}

/// SubmitSM 参数（GUI 构造后经通道发给会话线程）。
pub struct SubmitSm {
    pub src_ton: u8,
    pub src_npi: u8,
    pub src: String,
    pub dst_ton: u8,
    pub dst_npi: u8,
    pub dst: String,
    pub esm_class: u8,
    pub registered_delivery: u8,
    pub data_coding: u8,
    /// 已按 data_coding 编码好的短信内容
    pub payload: Vec<u8>,
}

/// esm/pid/priority/registered/replace/data_coding/default + 短信内容（<=254 字节内联，超长走 message_payload TLV）
fn push_message_fields(b: &mut Vec<u8>, esm: u8, registered: u8, data_coding: u8, payload: &[u8]) {
    b.push(esm);
    b.push(0); // protocol_id
    b.push(0); // priority_flag
    b.push(registered);
    b.push(0); // replace_if_present_flag
    b.push(data_coding);
    b.push(0); // sm_default_msg_id
    if payload.len() <= 254 {
        b.push(payload.len() as u8);
        b.extend_from_slice(payload);
    } else {
        // 超长：sm_length=0，内容放 message_payload TLV
        b.push(0);
        b.extend_from_slice(&TAG_MESSAGE_PAYLOAD.to_be_bytes());
        b.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        b.extend_from_slice(payload);
    }
}

pub fn encode_submit_sm(seq: u32, p: &SubmitSm) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, ""); // service_type
    b.push(p.src_ton);
    b.push(p.src_npi);
    put_coctet(&mut b, &p.src);
    b.push(p.dst_ton);
    b.push(p.dst_npi);
    put_coctet(&mut b, &p.dst);
    push_message_fields(&mut b, p.esm_class, p.registered_delivery, p.data_coding, &p.payload);
    pdu(SUBMIT_SM, 0, seq, b)
}

/// SubmitMulti 参数（多目标地址群发）
pub struct SubmitMulti {
    /// (ton, npi, addr)
    pub dests: Vec<(u8, u8, String)>,
    pub esm_class: u8,
    pub registered_delivery: u8,
    pub data_coding: u8,
    pub payload: Vec<u8>,
}

pub fn encode_submit_multi(seq: u32, p: &SubmitMulti) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, ""); // service_type
    b.push(p.dests.len() as u8); // number_of_dests
    for (ton, npi, addr) in &p.dests {
        b.push(1); // dest_flag: 1 = SME 地址
        b.push(*ton);
        b.push(*npi);
        put_coctet(&mut b, addr);
    }
    push_message_fields(&mut b, p.esm_class, p.registered_delivery, p.data_coding, &p.payload);
    pdu(SUBMIT_MULTI, 0, seq, b)
}

/// BroadcastSM 参数（SMPP v5 广播；仅 v5 支持，使用源地址作广播区域）
pub struct BroadcastSm {
    pub src_ton: u8,
    pub src_npi: u8,
    pub src: String,
    pub data_coding: u8,
    /// 已按 data_coding 编码好的广播内容
    pub payload: Vec<u8>,
}

pub fn encode_broadcast_sm(seq: u32, p: &BroadcastSm) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, ""); // service_type
    put_coctet(&mut b, ""); // message_id（广播请求置空）
    b.push(p.src_ton);
    b.push(p.src_npi);
    put_coctet(&mut b, &p.src);
    b.push(0); // priority_flag
    put_coctet(&mut b, ""); // schedule_delivery_time
    put_coctet(&mut b, ""); // validity_period
    b.push(p.data_coding);
    b.push(0); // sm_default_msg_id
    // 广播区域 TLV：格式 0x01 = 别名范围（ton/npi/地址）
    let mut area = vec![0x01u8, p.src_ton, p.src_npi];
    area.extend_from_slice(p.src.as_bytes());
    area.push(0);
    b.extend_from_slice(&TAG_BROADCAST_AREA_IDENTIFIER.to_be_bytes());
    b.extend_from_slice(&(area.len() as u16).to_be_bytes());
    b.extend_from_slice(&area);
    // 广播内容 TLV：data_coding + 内容
    let mut content = vec![p.data_coding];
    content.extend_from_slice(&p.payload);
    b.extend_from_slice(&TAG_BROADCAST_CONTENT_TYPE.to_be_bytes());
    b.extend_from_slice(&(content.len() as u16).to_be_bytes());
    b.extend_from_slice(&content);
    pdu(BROADCAST_SM, 0, seq, b)
}

pub struct QuerySm {
    pub message_id: String,
    pub src_ton: u8,
    pub src_npi: u8,
    pub src: String,
}

pub fn encode_query_sm(seq: u32, p: &QuerySm) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, &p.message_id);
    b.push(p.src_ton);
    b.push(p.src_npi);
    put_coctet(&mut b, &p.src);
    pdu(QUERY_SM, 0, seq, b)
}

pub struct CancelSm {
    pub message_id: String,
    pub src: String,
}

pub fn encode_cancel_sm(seq: u32, p: &CancelSm) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, ""); // service_type
    put_coctet(&mut b, &p.message_id);
    b.push(0); // src_ton
    b.push(0); // src_npi
    put_coctet(&mut b, &p.src);
    b.push(0); // dst_ton
    b.push(0); // dst_npi
    put_coctet(&mut b, ""); // destination_addr
    pdu(CANCEL_SM, 0, seq, b)
}

pub struct ReplaceSm {
    pub message_id: String,
    pub src: String,
    pub registered_delivery: u8,
    pub data_coding: u8,
    /// 新短信内容（<=254 字节）
    pub payload: Vec<u8>,
}

pub fn encode_replace_sm(seq: u32, p: &ReplaceSm) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, &p.message_id);
    b.push(0); // src_ton
    b.push(0); // src_npi
    put_coctet(&mut b, &p.src);
    b.push(p.registered_delivery);
    b.push(p.data_coding);
    let len = p.payload.len().min(254) as u8;
    b.push(len);
    b.extend_from_slice(&p.payload[..len as usize]);
    pdu(REPLACE_SM, 0, seq, b)
}

pub struct DataSm {
    pub src_ton: u8,
    pub src_npi: u8,
    pub src: String,
    pub dst_ton: u8,
    pub dst_npi: u8,
    pub dst: String,
    pub registered_delivery: u8,
    pub data_coding: u8,
    /// 内容放 message_payload TLV（可为空）
    pub payload: Vec<u8>,
}

pub fn encode_data_sm(seq: u32, p: &DataSm) -> Vec<u8> {
    let mut b = Vec::new();
    put_coctet(&mut b, ""); // service_type
    b.push(p.src_ton);
    b.push(p.src_npi);
    put_coctet(&mut b, &p.src);
    b.push(p.dst_ton);
    b.push(p.dst_npi);
    put_coctet(&mut b, &p.dst);
    b.push(0); // esm_class
    b.push(p.registered_delivery);
    b.push(p.data_coding);
    if !p.payload.is_empty() {
        b.extend_from_slice(&TAG_MESSAGE_PAYLOAD.to_be_bytes());
        b.extend_from_slice(&(p.payload.len() as u16).to_be_bytes());
        b.extend_from_slice(&p.payload);
    }
    pdu(DATA_SM, 0, seq, b)
}

/// QuerySMResp.message_state 文案
pub fn message_state_text(state: u8) -> &'static str {
    match state {
        1 => "ENROUTE(投递中)",
        2 => "DELIVERED(已送达)",
        3 => "EXPIRED(已过期)",
        4 => "DELETED(已删除)",
        5 => "UNDELIVERABLE(无法投递)",
        6 => "ACCEPTED(已接受)",
        7 => "UNKNOWN(未知)",
        8 => "REJECTED(已拒绝)",
        _ => "未知状态",
    }
}

// ---------- 解码 ----------

pub enum Pdu {
    /// bind_transmitter/receiver/transceiver 响应（body 布局相同）
    BindResp {
        status: u32,
        seq: u32,
        system_id: String,
    },
    SubmitSmResp {
        status: u32,
        seq: u32,
        message_id: String,
    },
    SubmitMultiResp {
        status: u32,
        seq: u32,
        message_id: String,
        /// 未成功地址: (ton, npi, addr, error_code)
        unsuccess: Vec<(u8, u8, String, u8)>,
    },
    QuerySmResp {
        status: u32,
        seq: u32,
        message_id: String,
        final_date: String,
        message_state: u8,
    },
    CancelSmResp {
        status: u32,
        seq: u32,
        message_id: String,
    },
    ReplaceSmResp {
        status: u32,
        seq: u32,
        message_id: String,
    },
    DataSmResp {
        status: u32,
        seq: u32,
        message_id: String,
    },
    BroadcastSmResp {
        status: u32,
        seq: u32,
        message_id: String,
    },
    DeliverSm {
        seq: u32,
        src: String,
        dst: String,
        data_coding: u8,
        message: Vec<u8>,
    },
    EnquireLink {
        seq: u32,
    },
    EnquireLinkResp,
    Unbind {
        seq: u32,
    },
    UnbindResp,
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Reader { b, pos: 0 }
    }
    fn need(&self, n: usize) -> Result<(), String> {
        if self.pos + n > self.b.len() {
            Err("PDU 长度不足".to_string())
        } else {
            Ok(())
        }
    }
    fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        let v = self.b[self.pos];
        self.pos += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, String> {
        self.need(2)?;
        let v = u16::from_be_bytes([self.b[self.pos], self.b[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }
    fn u32(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let v = u32::from_be_bytes(self.b[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        self.need(n)?;
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    /// NUL 结尾字符串（允许空串：立即遇到 0）
    fn coctet(&mut self) -> Result<String, String> {
        let start = self.pos;
        while self.pos < self.b.len() && self.b[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.b.len() {
            return Err("缺少 NUL 结尾".to_string());
        }
        let s = String::from_utf8_lossy(&self.b[start..self.pos]).into_owned();
        self.pos += 1; // 跳过 NUL
        Ok(s)
    }
    fn done(&self) -> bool {
        self.pos >= self.b.len()
    }
}

/// 解析 unsuccess_sme TLV: n + n*(ton, npi, addr\0, error)
fn parse_unsuccess_sme(val: &[u8]) -> Vec<(u8, u8, String, u8)> {
    let mut out = Vec::new();
    if val.is_empty() {
        return out;
    }
    let n = val[0] as usize;
    let mut r = Reader::new(&val[1..]);
    for _ in 0..n {
        let (Ok(ton), Ok(npi), Ok(addr), Ok(err)) = (r.u8(), r.u8(), r.coctet(), r.u8()) else {
            break;
        };
        out.push((ton, npi, addr, err));
    }
    out
}

/// 解码一条完整 PDU 帧（含 16 字节头）。
pub fn decode(frame: &[u8]) -> Result<Pdu, String> {
    if frame.len() < 16 {
        return Err("PDU 帧不足 16 字节".to_string());
    }
    let mut h = Reader::new(frame);
    let _len = h.u32()?;
    let id = h.u32()?;
    let status = h.u32()?;
    let seq = h.u32()?;
    let body = &frame[16..];
    match id {
        BIND_RECEIVER_RESP | BIND_TRANSMITTER_RESP | BIND_TRANSCEIVER_RESP => {
            // bind 失败时服务端可能返回空 body 或不含 system_id（规范允许），宽松解析以透出 status
            let mut r = Reader::new(body);
            let system_id = r.coctet().unwrap_or_default();
            Ok(Pdu::BindResp { status, seq, system_id })
        }
        SUBMIT_SM_RESP => {
            // 失败响应可能无 message_id，同样宽松解析
            let mut r = Reader::new(body);
            let message_id = r.coctet().unwrap_or_default();
            Ok(Pdu::SubmitSmResp { status, seq, message_id })
        }
        SUBMIT_MULTI_RESP => {
            let mut r = Reader::new(body);
            let message_id = r.coctet()?;
            let mut unsuccess = Vec::new();
            while !r.done() {
                let tag = r.u16()?;
                let tlv_len = r.u16()?;
                let val = r.take(tlv_len as usize)?;
                if tag == TAG_UNSUCCESS_SME {
                    unsuccess = parse_unsuccess_sme(val);
                }
            }
            Ok(Pdu::SubmitMultiResp { status, seq, message_id, unsuccess })
        }
        QUERY_SM_RESP => {
            let mut r = Reader::new(body);
            let message_id = r.coctet()?;
            let final_date = r.coctet()?;
            let message_state = r.u8()?;
            let _error_code = r.u8()?;
            Ok(Pdu::QuerySmResp { status, seq, message_id, final_date, message_state })
        }
        CANCEL_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::CancelSmResp { status, seq, message_id: r.coctet()? })
        }
        REPLACE_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::ReplaceSmResp { status, seq, message_id: r.coctet()? })
        }
        DATA_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::DataSmResp { status, seq, message_id: r.coctet()? })
        }
        BROADCAST_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::BroadcastSmResp { status, seq, message_id: r.coctet()? })
        }
        DELIVER_SM => {
            let mut r = Reader::new(body);
            let _service_type = r.coctet()?;
            let _src_ton = r.u8()?;
            let _src_npi = r.u8()?;
            let src = r.coctet()?;
            let _dst_ton = r.u8()?;
            let _dst_npi = r.u8()?;
            let dst = r.coctet()?;
            let _esm = r.u8()?;
            let _pid = r.u8()?;
            let _prio = r.u8()?;
            let _registered = r.u8()?;
            let _replace = r.u8()?;
            let data_coding = r.u8()?;
            let _default_id = r.u8()?;
            let sm_len = r.u8()?;
            let mut message = r.take(sm_len as usize)?.to_vec();
            // 剩余 TLV：关注 message_payload
            while !r.done() {
                let tag = r.u16()?;
                let tlv_len = r.u16()?;
                let val = r.take(tlv_len as usize)?;
                if tag == TAG_MESSAGE_PAYLOAD {
                    message = val.to_vec();
                }
            }
            Ok(Pdu::DeliverSm { seq, src, dst, data_coding, message })
        }
        ENQUIRE_LINK => Ok(Pdu::EnquireLink { seq }),
        ENQUIRE_LINK_RESP => Ok(Pdu::EnquireLinkResp),
        UNBIND => Ok(Pdu::Unbind { seq }),
        UNBIND_RESP => Ok(Pdu::UnbindResp),
        other => Err(format!("不支持的 PDU: 0x{other:08X}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gsm7_8n_chars_no_panic() {
        // 长度为 8 的倍数的 GSM-7 文本曾触发 pack_codes 越界写
        for n in [8usize, 16, 160] {
            let text = "a".repeat(n);
            let (dc, bytes) = encode_message(&text, EncodingMode::Gsm7).unwrap();
            assert_eq!(dc, 0);
            assert_eq!(bytes.len(), n * 7 / 8);
        }
    }

    #[test]
    fn gsm7_long_last_seg_no_panic() {
        // UDH 分段时最后一段长度 ≡ 2 (mod 8) 曾触发越界写
        let parts = build_message_parts(&"a".repeat(163), EncodingMode::Gsm7, 1).unwrap();
        assert_eq!(parts.len(), 2);
        // 第 2 段：(6+10) 个 septet = 112 bits = 14 字节（UDH 嵌入在打包流内）
        assert_eq!(parts[1].payload.len(), 14);
    }

    #[test]
    fn bind_resp_empty_body_tolerant() {
        // bind 失败响应 body 可为空，解析不应报错且需透出 status
        let f = pdu(BIND_TRANSCEIVER_RESP, 0x0000_000E, 3, Vec::new());
        match decode(&f).unwrap() {
            Pdu::BindResp { status, seq, system_id } => {
                assert_eq!(status, 0x0000_000E);
                assert_eq!(seq, 3);
                assert_eq!(system_id, "");
            }
            _ => panic!("应为 BindResp"),
        }
    }

    fn header_of(frame: &[u8]) -> (u32, u32, u32, u32) {
        (
            u32::from_be_bytes(frame[0..4].try_into().unwrap()),
            u32::from_be_bytes(frame[4..8].try_into().unwrap()),
            u32::from_be_bytes(frame[8..12].try_into().unwrap()),
            u32::from_be_bytes(frame[12..16].try_into().unwrap()),
        )
    }

    #[test]
    fn bind_transceiver_layout() {
        let f = encode_bind(BIND_TRANSCEIVER, 7, "user", "pass", "t", SmppVersion::V34);
        let (len, id, status, seq) = header_of(&f);
        assert_eq!(len, f.len() as u32);
        assert_eq!(id, BIND_TRANSCEIVER);
        assert_eq!(status, 0);
        assert_eq!(seq, 7);
        // body: user\0 pass\0 t\0 0x34 0 0 \0
        assert_eq!(&f[16..], b"user\0pass\0t\0\x34\x00\x00\x00");
    }

    #[test]
    fn bind_v5_interface_version() {
        let f = encode_bind(BIND_TRANSCEIVER, 1, "user", "pass", "t", SmppVersion::V5);
        // interface_version 是 body 第 4 个字段（system_id\0 + password\0 + system_type\0 之后）
        assert_eq!(f[16 + 5 + 5 + 2], 0x50);
    }

    #[test]
    fn submit_sm_short_payload_uses_sm_length() {
        let p = SubmitSm {
            src_ton: 5, src_npi: 0, src: "Abacus".into(),
            dst_ton: 1, dst_npi: 1, dst: "447700111222".into(),
            esm_class: 0,
            registered_delivery: 1, data_coding: 0,
            payload: b"Hello".to_vec(),
        };
        let f = encode_submit_sm(3, &p);
        let (len, id, _, seq) = header_of(&f);
        assert_eq!((len as usize, id, seq), (f.len(), SUBMIT_SM, 3));
        assert_eq!(f[f.len() - 6], 5); // sm_length
        assert_eq!(&f[f.len() - 5..], b"Hello");
    }

    #[test]
    fn submit_sm_long_payload_uses_message_payload_tlv() {
        let p = SubmitSm {
            src_ton: 0, src_npi: 0, src: "a".into(),
            dst_ton: 1, dst_npi: 1, dst: "123".into(),
            esm_class: 0,
            registered_delivery: 0, data_coding: 8,
            payload: vec![0x41; 300],
        };
        let f = encode_submit_sm(1, &p);
        // TLV tag(2) + len(2) 位于 short_message 区之后
        let tlv = &f[f.len() - 300 - 4..f.len() - 300];
        assert_eq!(tlv, &[0x04, 0x24, 0x01, 0x2C]); // message_payload, len=300
        assert_eq!(f[f.len() - 300 - 5], 0); // sm_length = 0
    }

    #[test]
    fn deliver_sm_roundtrip() {
        // 手工组装 DeliverSM 帧（本工具不发送 DeliverSM，仅在测试中模拟对端）
        let mut b = Vec::new();
        put_coctet(&mut b, ""); // service_type
        b.push(1); b.push(1); put_coctet(&mut b, "10086");
        b.push(1); b.push(0); put_coctet(&mut b, "13800138000");
        b.push(0); b.push(0); b.push(0);
        b.push(1); b.push(0);
        b.push(8); // data_coding = UCS2
        b.push(0);
        let text = "你好";
        let payload = to_ucs2(text);
        b.push(payload.len() as u8);
        b.extend_from_slice(&payload);
        let frame = pdu(DELIVER_SM, 0, 42, b);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm { seq, src, dst, data_coding, message } => {
                assert_eq!(seq, 42);
                assert_eq!(src, "10086");
                assert_eq!(dst, "13800138000");
                assert_eq!(data_coding, 8);
                assert_eq!(decode_message(data_coding, &message), text);
            }
            _ => panic!("应为 DeliverSm"),
        }
    }

    #[test]
    fn enquire_link_empty_body() {
        let f = encode_enquire_link(9);
        assert_eq!(f.len(), 16);
        match decode(&f).unwrap() {
            Pdu::EnquireLink { seq } => assert_eq!(seq, 9),
            _ => panic!("应为 EnquireLink"),
        }
    }

    #[test]
    fn unknown_pdu_is_error() {
        let f = pdu(0x0000_9999, 0, 1, Vec::new());
        assert!(decode(&f).is_err());
    }

    #[test]
    fn query_sm_and_resp_layout() {
        let f = encode_query_sm(5, &QuerySm { message_id: "abc".into(), src_ton: 1, src_npi: 1, src: "8613800".into() });
        let (_, id, _, _) = header_of(&f);
        assert_eq!(id, QUERY_SM);
        assert_eq!(&f[16..], b"abc\0\x01\x018613800\0");
        // 响应：message_id\0 final_date\0 state error
        let mut body = Vec::new();
        put_coctet(&mut body, "abc");
        put_coctet(&mut body, "20261127000000");
        body.push(2); // DELIVERED
        body.push(0);
        let resp = pdu(QUERY_SM_RESP, 0, 5, body);
        match decode(&resp).unwrap() {
            Pdu::QuerySmResp { status, seq, message_id, final_date, message_state, .. } => {
                assert_eq!((status, seq, message_id.as_str(), final_date.as_str(), message_state),
                    (0, 5, "abc", "20261127000000", 2));
            }
            _ => panic!("应为 QuerySmResp"),
        }
    }

    #[test]
    fn data_sm_with_payload_tlv() {
        let f = encode_data_sm(9, &DataSm {
            src_ton: 5, src_npi: 0, src: "SMSC".into(),
            dst_ton: 1, dst_npi: 1, dst: "123".into(),
            registered_delivery: 1, data_coding: 8,
            payload: vec![0x41, 0x42],
        });
        let (_, id, _, _) = header_of(&f);
        assert_eq!(id, DATA_SM);
        assert_eq!(&f[f.len() - 6..], &[0x04, 0x24, 0x00, 0x02, 0x41, 0x42]);
        // 响应
        let mut body = Vec::new();
        put_coctet(&mut body, "mid1");
        let resp = pdu(DATA_SM_RESP, 0, 9, body);
        match decode(&resp).unwrap() {
            Pdu::DataSmResp { status, seq, message_id } => {
                assert_eq!((status, seq, message_id.as_str()), (0, 9, "mid1"));
            }
            _ => panic!("应为 DataSmResp"),
        }
    }

    #[test]
    fn ucs2_roundtrip() {
        let (dc, bytes) = encode_message("中文ABC", EncodingMode::Ucs2).unwrap();
        assert_eq!(dc, 8);
        assert_eq!(decode_message(dc, &bytes), "中文ABC");
        // Auto 模式 "Hello" 走 GSM-7 打包（data_coding=0，内容非裸字节，不再做文本回环）
        let (dc, bytes) = encode_message("Hello", EncodingMode::Auto).unwrap();
        assert_eq!(dc, 0);
        assert_eq!(bytes.len(), 5); // 5 septets -> 5 bytes
    }

    #[test]
    fn gsm7_pack_known_vector() {
        // GSM 03.38 经典测试向量
        let (dc, bytes) = encode_message("hellohello", EncodingMode::Gsm7).unwrap();
        assert_eq!(dc, 0);
        assert_eq!(bytes, [0xE8, 0x32, 0x9B, 0xFD, 0x46, 0x97, 0xD9, 0xEC, 0x37]);
    }

    #[test]
    fn gsm7_strict_rejects_unsupported() {
        assert!(encode_message("中文", EncodingMode::Gsm7).is_err());
        // Auto 模式回退 UCS2
        let (dc, _) = encode_message("中文", EncodingMode::Auto).unwrap();
        assert_eq!(dc, 8);
    }

    #[test]
    fn gsm7_ext_charset_costs_two_septets() {
        // € 是扩展字符（0x1B 0x65）
        let (dc, bytes) = encode_message("€", EncodingMode::Gsm7).unwrap();
        assert_eq!(dc, 0);
        assert_eq!(bytes, [0x9B, 0x32]);
        let (dc, bytes) = encode_message("a€", EncodingMode::Gsm7).unwrap();
        assert_eq!(dc, 0);
        assert_eq!(bytes, [0xE1, 0x4D, 0x19]);
    }

    #[test]
    fn gsm7_long_message_splits_with_udh() {
        // 200 个普通字符 -> 2 段（153 + 47）
        let text = "a".repeat(200);
        let parts = build_message_parts(&text, EncodingMode::Gsm7, 0x7B).unwrap();
        assert_eq!(parts.len(), 2);
        let p1 = &parts[0];
        assert_eq!(p1.esm_class, ESM_UDHI);
        assert_eq!(p1.data_coding, 0);
        assert_eq!(p1.payload[0], 0x00);
        assert_eq!(&p1.payload[..5], &[0x00, 0x03, 0x7B, 2, 1]);
        assert_eq!(p1.payload.len(), 140); // (6+153)*7 = 1113 bits
        let p2 = &parts[1];
        assert_eq!(&p2.payload[..5], &[0x00, 0x03, 0x7B, 2, 2]);
    }

    #[test]
    fn gsm7_split_does_not_break_ext_pair() {
        // 152 个 'a' + €（2 septet）+ 152 个 'b'：€ 恰好横跨 153 边界
        let text = format!("{}€{}", "a".repeat(152), "b".repeat(152));
        let parts = build_message_parts(&text, EncodingMode::Gsm7, 1).unwrap();
        // € 不能被切开：part1 = a×152（139 字节），part2 = €+b×151（153 septet，140 字节），part3 = b×1
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].payload.len(), 139); // (6+152)*7 = 1106 bits
        assert_eq!(parts[1].payload.len(), 140); // (6+153)*7 = 1113 bits
        assert_eq!(parts[2].payload.len(), 7); // (6+1)*7 = 49 bits
    }

    #[test]
    fn ucs2_long_message_splits_with_udh() {
        let text = "中".repeat(120); // 120 units > 70
        let parts = build_message_parts(&text, EncodingMode::Ucs2, 9).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].data_coding, 8);
        assert_eq!(parts[0].payload.len(), 5 + 67 * 2);
        assert_eq!(&parts[0].payload[..5], &[0x00, 0x03, 9, 2, 1]);
        assert_eq!(parts[1].payload.len(), 5 + (120 - 67) * 2);
    }

    #[test]
    fn submit_multi_roundtrip() {
        let f = encode_submit_multi(11, &SubmitMulti {
            dests: vec![
                (1, 1, "8613800138000".into()),
                (5, 0, "Abacus".into()),
            ],
            esm_class: 0,
            registered_delivery: 1,
            data_coding: 0,
            payload: b"Hi".to_vec(),
        });
        let (len, id, _, seq) = header_of(&f);
        assert_eq!((len as usize, id, seq), (f.len(), SUBMIT_MULTI, 11));
        // number_of_dests（f[16] 为 service_type 的 NUL 结尾）
        assert_eq!(f[17], 2);
        // dest_flag(1) ton npi（f[16]=service_type NUL，f[17]=number_of_dests）
        assert_eq!(&f[18..21], &[1, 1, 1]);
        // 响应：message_id + unsuccess_sme TLV（1 个失败地址）
        let mut body = Vec::new();
        put_coctet(&mut body, "mid77");
        let mut tlv_val = vec![1u8];
        tlv_val.push(1);
        tlv_val.push(1);
        put_coctet(&mut tlv_val, "8613800138000");
        tlv_val.push(0x0B); // invalid dest flag
        body.extend_from_slice(&TAG_UNSUCCESS_SME.to_be_bytes());
        body.extend_from_slice(&(tlv_val.len() as u16).to_be_bytes());
        body.extend_from_slice(&tlv_val);
        let resp = pdu(SUBMIT_MULTI_RESP, 0, 11, body);
        match decode(&resp).unwrap() {
            Pdu::SubmitMultiResp { status, seq, message_id, unsuccess } => {
                assert_eq!((status, seq, message_id.as_str()), (0, 11, "mid77"));
                assert_eq!(unsuccess, vec![(1, 1, "8613800138000".to_string(), 0x0B)]);
            }
            _ => panic!("应为 SubmitMultiResp"),
        }
    }

    #[test]
    fn broadcast_sm_layout() {
        let f = encode_broadcast_sm(21, &BroadcastSm {
            src_ton: 1,
            src_npi: 1,
            src: "10086".into(),
            data_coding: 8,
            payload: vec![0x4F, 0x60],
        });
        let (len, id, _, seq) = header_of(&f);
        assert_eq!((len as usize, id, seq), (f.len(), BROADCAST_SM, 21));
        // body 前缀: service_type\0 message_id\0 ton npi src\0 prio sched\0 valid\0 dc default
        assert_eq!(
            &f[16..31],
            b"\0\0\x01\x0110086\0\x00\0\0\x08\x00"
        );
        // 广播区域 TLV（0x0381，格式 0x01 别名范围: ton npi addr\0）
        let mut area = Vec::new();
        area.extend_from_slice(&TAG_BROADCAST_AREA_IDENTIFIER.to_be_bytes());
        area.extend_from_slice(&9u16.to_be_bytes());
        area.extend_from_slice(&[0x01, 1, 1]);
        area.extend_from_slice(b"10086\0");
        // 广播内容 TLV（0x0380，data_coding + 内容）
        let mut content = Vec::new();
        content.extend_from_slice(&TAG_BROADCAST_CONTENT_TYPE.to_be_bytes());
        content.extend_from_slice(&3u16.to_be_bytes());
        content.extend_from_slice(&[8, 0x4F, 0x60]);
        assert_eq!(&f[31..], &[area, content].concat());
        // 响应：message_id\0
        let mut body = Vec::new();
        put_coctet(&mut body, "bcid1");
        let resp = pdu(BROADCAST_SM_RESP, 0, 21, body);
        match decode(&resp).unwrap() {
            Pdu::BroadcastSmResp { status, seq, message_id } => {
                assert_eq!((status, seq, message_id.as_str()), (0, 21, "bcid1"));
            }
            _ => panic!("应为 BroadcastSmResp"),
        }
    }
}
