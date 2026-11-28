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
/// 单条 PDU 用户数据上限：message_payload TLV 长度字段为 u16（65535），
/// 且 BroadcastSM 内容 TLV 还要额外带 1 字节 data_coding，故留 1 字节余量
const MAX_USER_DATA_LEN: usize = 65_534;
/// UDH 8-bit 参考号的分段总数上限
const MAX_PARTS: usize = 255;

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
        return vec![SmsPart {
            esm_class: 0,
            data_coding: 0,
            payload,
        }];
    }
    let segs = split_gsm7(codes, GSM7_PART_SEPTETS);
    let total = segs.len() as u8;
    segs.iter()
        .enumerate()
        .map(|(i, seg)| {
            let mut payload = Vec::new();
            // UDH: UDHL(05) + IEI(00, 8-bit 参考号) + IEDL(03) + ref/total/seq
            payload.extend_from_slice(&[0x05, 0x00, 0x03, udh_ref, total, (i + 1) as u8]);
            pack_codes(seg, 7, &mut payload); // 6 字节 UDH 占 7 个 septet（含 1 个填充位）
            SmsPart {
                esm_class: ESM_UDHI,
                data_coding: 0,
                payload,
            }
        })
        .collect()
}

fn ucs2_parts(text: &str, udh_ref: u8) -> Vec<SmsPart> {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= UCS2_SINGLE_CHARS {
        return vec![SmsPart {
            esm_class: 0,
            data_coding: 8,
            payload: to_ucs2(text),
        }];
    }
    // 按字符边界切分，避免把代理对（非 BMP 字符的 2 个 UTF-16 单元）拆到两段
    let mut segments: Vec<&[u16]> = Vec::new();
    let mut start = 0usize;
    let mut used = 0usize;
    for ch in text.chars() {
        let n = ch.len_utf16();
        if used + n > UCS2_PART_CHARS && used > 0 {
            segments.push(&units[start..start + used]);
            start += used;
            used = 0;
        }
        used += n;
    }
    if used > 0 {
        segments.push(&units[start..start + used]);
    }
    let total = segments.len() as u8;
    segments
        .iter()
        .enumerate()
        .map(|(i, chunk)| {
            let mut payload = vec![0x05, 0x00, 0x03, udh_ref, total, (i + 1) as u8];
            for u in *chunk {
                payload.extend_from_slice(&u.to_be_bytes());
            }
            SmsPart {
                esm_class: ESM_UDHI,
                data_coding: 8,
                payload,
            }
        })
        .collect()
}

/// 文本 -> 发送分段。GSM-7 严格模式下不支持字符报错。
pub fn build_message_parts(
    text: &str,
    mode: EncodingMode,
    udh_ref: u8,
) -> Result<Vec<SmsPart>, String> {
    let parts = match mode {
        EncodingMode::Ascii => {
            if text.len() > MAX_USER_DATA_LEN {
                return Err(format!("内容超过 {MAX_USER_DATA_LEN} 字节上限"));
            }
            vec![SmsPart {
                esm_class: 0,
                // IA5/ASCII 对应 data_coding=0x01；0x00 是 SMSC 默认字母表（GSM 7-bit）
                data_coding: 1,
                payload: text.as_bytes().to_vec(),
            }]
        }
        EncodingMode::Ucs2 => ucs2_parts(text, udh_ref),
        EncodingMode::Gsm7 => {
            let codes =
                gsm7_codes(text).ok_or_else(|| "包含 GSM-7 字符集不支持的字符".to_string())?;
            gsm7_parts(&codes, udh_ref)
        }
        EncodingMode::Auto => match gsm7_codes(text) {
            Some(codes) => gsm7_parts(&codes, udh_ref),
            None => ucs2_parts(text, udh_ref),
        },
    };
    // UDH 参考号只有 1 字节，分段总数不能超过 255
    if parts.len() > MAX_PARTS {
        return Err(format!("内容过长，分段数超过 {MAX_PARTS} 段"));
    }
    Ok(parts)
}

/// 文本 -> (data_coding, 字节)。ASCII 直接裸字节（data_coding=1），其余 UTF-16BE（data_coding=8）。
/// Auto/Gsm7 优先 GSM-7 打包；Gsm7 严格模式下不支持字符返回错误。
pub fn encode_message(text: &str, mode: EncodingMode) -> Result<(u8, Vec<u8>), String> {
    let out = match mode {
        EncodingMode::Auto | EncodingMode::Gsm7 => match gsm7_codes(text) {
            Some(codes) => {
                let mut packed = Vec::new();
                pack_codes(&codes, 0, &mut packed);
                (0, packed)
            }
            None if mode == EncodingMode::Auto => (8, to_ucs2(text)),
            None => return Err("包含 GSM-7 字符集不支持的字符".into()),
        },
        EncodingMode::Ascii => (1, text.as_bytes().to_vec()),
        EncodingMode::Ucs2 => (8, to_ucs2(text)),
    };
    // DataSM/BroadcastSM 走 message_payload / 广播内容 TLV，长度字段为 u16
    if out.1.len() > MAX_USER_DATA_LEN {
        return Err(format!("内容超过 {MAX_USER_DATA_LEN} 字节上限"));
    }
    Ok(out)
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

/// 取第 idx 个 septet（7-bit）；越界返回 None
fn septet_at(bytes: &[u8], idx: usize) -> Option<u8> {
    let bit = idx * 7;
    if bit + 7 > bytes.len() * 8 {
        return None;
    }
    let byte = bit / 8;
    let shift = bit % 8;
    let mut v = (bytes[byte] as u16) >> shift;
    if shift > 1 && byte + 1 < bytes.len() {
        v |= (bytes[byte + 1] as u16) << (8 - shift);
    }
    Some((v & 0x7F) as u8)
}

/// GSM 7-bit 解包（pack_codes 的逆过程），用于解析状态报告 text: 里回显的打包内容；
/// start 为起始 septet 下标（跳过 UDH 时使用）
fn unpack_gsm7(bytes: &[u8], start: usize) -> String {
    let mut out = String::new();
    let mut i = start;
    while let Some(code) = septet_at(bytes, i) {
        if code == 0x1B {
            // 扩展字符：下一个 septet 查扩展表
            i += 1;
            let Some(ext) = septet_at(bytes, i) else {
                break;
            };
            out.push(
                GSM7_EXT
                    .iter()
                    .find(|(_, c)| *c == ext)
                    .map(|(ch, _)| *ch)
                    .unwrap_or('?'),
            );
        } else {
            out.push(GSM7_BASIC.chars().nth(code as usize).unwrap_or('?'));
        }
        i += 1;
    }
    out
}

/// DeliverSM 文本解码。SMSC 状态报告（esm_class bits5-2=0x04）的头部固定为 ASCII，
/// 但 text: 后缀通常是原样回显的原始用户数据字节（GSM-7 打包或 UCS2），
/// 这里按 data_coding 分别解开，避免日志乱码。
pub fn decode_deliver(esm_class: u8, data_coding: u8, message: &[u8]) -> String {
    if esm_class & 0x3C != 0x04 {
        return decode_message(data_coding, message);
    }
    let marker = b"text:";
    let Some(pos) = message.windows(marker.len()).position(|w| w == marker) else {
        return decode_message(data_coding, message);
    };
    let prefix = String::from_utf8_lossy(&message[..pos + marker.len()]);
    let tail = &message[pos + marker.len()..];
    format!("{prefix}{}", decode_receipt_tail(data_coding, tail))
}

/// 检测回显内容开头的 UDH（编码前写入的原始 UDH 字节），返回 UDH 字节数
fn udh_bytes(tail: &[u8]) -> Option<usize> {
    let udhl = *tail.first()? as usize;
    if tail.len() < 1 + udhl || udhl < 3 {
        return None;
    }
    match (udhl, tail[1], tail[2]) {
        (5, 0x00, 0x03) => Some(6),
        (6, 0x08, 0x04) => Some(7),
        _ => None,
    }
}

/// 状态报告 text: 后缀解码（SMSC 一般原样回显用户数据字节，多段消息还会带上 UDH）
fn decode_receipt_tail(data_coding: u8, tail: &[u8]) -> String {
    if tail.is_empty() {
        return String::new();
    }
    match data_coding {
        // GSM 7-bit 打包回显；若本身已是可读 ASCII 则不再解包。
        // 多段消息前端是 6/7 字节原始 UDH，用户数据从 UDH 之后的 septet 开始。
        0 => {
            if tail.iter().all(|b| (0x20..0x7F).contains(b)) {
                String::from_utf8_lossy(tail).into_owned()
            } else {
                let skip = udh_bytes(tail).map_or(0, |n| (n * 8 + 6) / 7);
                unpack_gsm7(tail, skip)
            }
        }
        // UCS2 回显；可能被截断成奇数长度，丢弃最后一个不完整单元
        8 => {
            let data = &tail[udh_bytes(tail).unwrap_or(0)..];
            let even = data.len() - data.len() % 2;
            let units: Vec<u16> = data[..even]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_be_bytes(*p))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => decode_message(data_coding, tail),
    }
}

/// 解析 UDH 拼接信息：(参考号, 总段数, 段序号)
fn udh_info(data: &[u8]) -> Option<(u16, u8, u8)> {
    match udh_bytes(data)? {
        6 => Some((data[3] as u16, data[4], data[5])),
        7 => Some((u16::from_be_bytes([data[3], data[4]]), data[5], data[6])),
        _ => None,
    }
}

/// DeliverSM 摘要：编码方式 + 拼接段信息（存在 UDH 时）
pub fn deliver_summary(esm_class: u8, data_coding: u8, message: &[u8]) -> String {
    let enc = match data_coding {
        0 => "GSM7".to_string(),
        1 => "ASCII".to_string(),
        8 => "UCS2".to_string(),
        other => return format!("dc=0x{other:02X}"),
    };
    let udh = if esm_class & 0x3C == 0x04 {
        // 状态报告的 UDH 位于 text: 回显内容开头
        message
            .windows(5)
            .position(|w| w == b"text:")
            .and_then(|p| udh_info(&message[p + 5..]))
    } else {
        udh_info(message)
    };
    match udh {
        Some((r, total, seq)) => format!("{enc}, 段{seq}/{total} ref={r}"),
        None => enc,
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
    b.push(0); // schedule_delivery_time：NULL（立即发送），字段必须占 1 字节
    b.push(0); // validity_period：NULL（SMSC 默认有效期），字段必须占 1 字节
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
    push_message_fields(
        &mut b,
        p.esm_class,
        p.registered_delivery,
        p.data_coding,
        &p.payload,
    );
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
    push_message_fields(
        &mut b,
        p.esm_class,
        p.registered_delivery,
        p.data_coding,
        &p.payload,
    );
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
    /// ESM class：bit0-1 为 SMSC 回执请求（0x01 表示请求回执）
    pub esm_class: u8,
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
    b.push(p.esm_class);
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
        /// 未成功地址: (ton, npi, addr, error_status_code)
        unsuccess: Vec<(u8, u8, String, u32)>,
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
        esm_class: u8,
        src: String,
        dst: String,
        data_coding: u8,
        message: Vec<u8>,
    },
    EnquireLink {
        seq: u32,
    },
    EnquireLinkResp {
        seq: u32,
    },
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

/// 解析 submit_multi_resp：失败响应可能无 message_id，宽松解析
fn parse_submit_multi_body(body: &[u8]) -> Result<(String, Vec<(u8, u8, String, u32)>), String> {
    let mut r = Reader::new(body);
    let message_id = r.coctet().unwrap_or_default();
    let mut unsuccess = Vec::new();
    if !r.done() {
        // no_unsuccess(1) + n×(dest_addr_ton, dest_addr_npi, destination_addr\0, error_status_code:4)
        let n = r.u8()?;
        for _ in 0..n {
            let ton = r.u8()?;
            let npi = r.u8()?;
            let addr = r.coctet()?;
            let err = r.u32()?;
            unsuccess.push((ton, npi, addr, err));
        }
    }
    Ok((message_id, unsuccess))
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
            Ok(Pdu::BindResp {
                status,
                seq,
                system_id,
            })
        }
        SUBMIT_SM_RESP => {
            // 失败响应可能无 message_id，同样宽松解析
            let mut r = Reader::new(body);
            let message_id = r.coctet().unwrap_or_default();
            Ok(Pdu::SubmitSmResp {
                status,
                seq,
                message_id,
            })
        }
        SUBMIT_MULTI_RESP => {
            let (message_id, unsuccess) = parse_submit_multi_body(body)?;
            Ok(Pdu::SubmitMultiResp {
                status,
                seq,
                message_id,
                unsuccess,
            })
        }
        QUERY_SM_RESP => {
            let mut r = Reader::new(body);
            let message_id = r.coctet()?;
            let final_date = r.coctet()?;
            let message_state = r.u8()?;
            let _error_code = r.u8()?;
            Ok(Pdu::QuerySmResp {
                status,
                seq,
                message_id,
                final_date,
                message_state,
            })
        }
        CANCEL_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::CancelSmResp {
                status,
                seq,
                message_id: r.coctet()?,
            })
        }
        REPLACE_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::ReplaceSmResp {
                status,
                seq,
                message_id: r.coctet()?,
            })
        }
        DATA_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::DataSmResp {
                status,
                seq,
                message_id: r.coctet()?,
            })
        }
        BROADCAST_SM_RESP => {
            let mut r = Reader::new(body);
            Ok(Pdu::BroadcastSmResp {
                status,
                seq,
                message_id: r.coctet()?,
            })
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
            let esm_class = r.u8()?;
            let _pid = r.u8()?;
            let _prio = r.u8()?;
            // deliver_sm 与 submit_sm 字段布局相同，schedule/validity 两个 C-Octet 字段必须读取
            let _schedule = r.coctet()?;
            let _validity = r.coctet()?;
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
            Ok(Pdu::DeliverSm {
                seq,
                esm_class,
                src,
                dst,
                data_coding,
                message,
            })
        }
        ENQUIRE_LINK => Ok(Pdu::EnquireLink { seq }),
        ENQUIRE_LINK_RESP => Ok(Pdu::EnquireLinkResp { seq }),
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
        // 第 2 段：(7+10) 个 septet = 119 bits = 15 字节（UDH 嵌入在打包流内）
        assert_eq!(parts[1].payload.len(), 15);
    }

    #[test]
    fn bind_resp_empty_body_tolerant() {
        // bind 失败响应 body 可为空，解析不应报错且需透出 status
        let f = pdu(BIND_TRANSCEIVER_RESP, 0x0000_000E, 3, Vec::new());
        match decode(&f).unwrap() {
            Pdu::BindResp {
                status,
                seq,
                system_id,
            } => {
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
            src_ton: 5,
            src_npi: 0,
            src: "Abacus".into(),
            dst_ton: 1,
            dst_npi: 1,
            dst: "447700111222".into(),
            esm_class: 0,
            registered_delivery: 1,
            data_coding: 0,
            payload: b"Hello".to_vec(),
        };
        let f = encode_submit_sm(3, &p);
        let (len, id, _, seq) = header_of(&f);
        assert_eq!((len as usize, id, seq), (f.len(), SUBMIT_SM, 3));
        assert_eq!(f[f.len() - 6], 5); // sm_length
        assert_eq!(&f[f.len() - 5..], b"Hello");
    }

    #[test]
    fn submit_sm_body_layout_matches_spec() {
        // 逐字段校验 body，防止漏掉 schedule_delivery_time / validity_period 导致对端错位
        let p = SubmitSm {
            src_ton: 5,
            src_npi: 0,
            src: "Abacus".into(),
            dst_ton: 1,
            dst_npi: 1,
            dst: "447700111222".into(),
            esm_class: 0,
            registered_delivery: 1,
            data_coding: 0,
            payload: b"Hello".to_vec(),
        };
        let f = encode_submit_sm(3, &p);
        let mut expected = Vec::new();
        put_coctet(&mut expected, ""); // service_type
        expected.extend_from_slice(&[5, 0]); // source_addr_ton / npi
        put_coctet(&mut expected, "Abacus");
        expected.extend_from_slice(&[1, 1]); // dest_addr_ton / npi
        put_coctet(&mut expected, "447700111222");
        expected.extend_from_slice(&[
            0, // esm_class
            0, // protocol_id
            0, // priority_flag
            0, // schedule_delivery_time（NULL）
            0, // validity_period（NULL）
            1, // registered_delivery
            0, // replace_if_present_flag
            0, // data_coding
            0, // sm_default_msg_id
            5, // sm_length
        ]);
        expected.extend_from_slice(b"Hello");
        assert_eq!(&f[16..], &expected[..]);
    }

    #[test]
    fn submit_sm_long_payload_uses_message_payload_tlv() {
        let p = SubmitSm {
            src_ton: 0,
            src_npi: 0,
            src: "a".into(),
            dst_ton: 1,
            dst_npi: 1,
            dst: "123".into(),
            esm_class: 0,
            registered_delivery: 0,
            data_coding: 8,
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
        b.push(1);
        b.push(1);
        put_coctet(&mut b, "10086");
        b.push(1);
        b.push(0);
        put_coctet(&mut b, "13800138000");
        b.push(0); // esm_class
        b.push(0); // protocol_id
        b.push(0); // priority_flag
        put_coctet(&mut b, ""); // schedule_delivery_time
        put_coctet(&mut b, ""); // validity_period
        b.push(1); // registered_delivery
        b.push(0); // replace_if_present_flag
        b.push(8); // data_coding = UCS2
        b.push(0); // sm_default_msg_id
        let text = "你好";
        let payload = to_ucs2(text);
        b.push(payload.len() as u8);
        b.extend_from_slice(&payload);
        let frame = pdu(DELIVER_SM, 0, 42, b);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm {
                seq,
                esm_class,
                src,
                dst,
                data_coding,
                message,
            } => {
                assert_eq!(seq, 42);
                assert_eq!(esm_class, 0);
                assert_eq!(src, "10086");
                assert_eq!(dst, "13800138000");
                assert_eq!(data_coding, 8);
                assert_eq!(decode_message(data_coding, &message), text);
            }
            _ => panic!("应为 DeliverSm"),
        }
    }

    #[test]
    fn deliver_sm_delivery_receipt_with_tlvs() {
        // 典型 DLR：ASCII 回执文本 + receipted_message_id/message_state TLV
        let mut b = Vec::new();
        put_coctet(&mut b, ""); // service_type
        b.push(0);
        b.push(0);
        put_coctet(&mut b, "639081000002");
        b.push(1);
        b.push(1);
        put_coctet(&mut b, "639081000002");
        b.push(0x04); // esm_class: SMSC Delivery Receipt
        b.push(0);
        b.push(0);
        put_coctet(&mut b, ""); // schedule_delivery_time
        put_coctet(&mut b, ""); // validity_period
        b.push(1); // registered_delivery
        b.push(0); // replace_if_present_flag
        b.push(0); // data_coding
        b.push(0); // sm_default_msg_id
        let text = "id:781712500100956160 sub:001 dlvrd:001 stat:DELIVRD err:000";
        b.push(text.len() as u8);
        b.extend_from_slice(text.as_bytes());
        let mid = b"781712500100956160";
        b.extend_from_slice(&0x001Eu16.to_be_bytes()); // receipted_message_id
        b.extend_from_slice(&(mid.len() as u16).to_be_bytes());
        b.extend_from_slice(mid);
        b.extend_from_slice(&0x0427u16.to_be_bytes()); // message_state
        b.extend_from_slice(&1u16.to_be_bytes());
        b.push(2); // DELIVERED

        let frame = pdu(DELIVER_SM, 0, 77, b);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm {
                seq,
                data_coding,
                message,
                ..
            } => {
                assert_eq!(seq, 77);
                assert_eq!(data_coding, 0);
                assert_eq!(String::from_utf8_lossy(&message), text);
            }
            _ => panic!("应为 DeliverSm"),
        }
    }

    /// 构造状态报告 deliver_sm：ASCII 头部 + 回显的原始用户数据
    fn receipt_frame(seq: u32, data_coding: u8, echo: &[u8]) -> Vec<u8> {
        let mut sm = b"id:781730922612391936 sub:001 dlvrd:001 stat:DELIVRD err:null text:".to_vec();
        sm.extend_from_slice(echo);
        let mut body = Vec::new();
        put_coctet(&mut body, ""); // service_type
        body.extend_from_slice(&[0, 0]);
        put_coctet(&mut body, "639081000002");
        body.extend_from_slice(&[1, 1]);
        put_coctet(&mut body, ""); // destination_addr
        body.push(0x04); // esm_class: SMSC Delivery Receipt
        body.extend_from_slice(&[0, 0]);
        put_coctet(&mut body, ""); // schedule_delivery_time
        put_coctet(&mut body, ""); // validity_period
        body.push(1); // registered_delivery
        body.push(0); // replace_if_present_flag
        body.push(data_coding);
        body.push(0); // sm_default_msg_id
        body.push(sm.len() as u8);
        body.extend_from_slice(&sm);
        pdu(DELIVER_SM, 0, seq, body)
    }

    #[test]
    fn delivery_receipt_multipart_ucs2_tail_skips_udh() {
        // 多段 UCS2：回显内容开头带 6 字节 UDH，不能当作 UCS2 码位显示
        let text = "你好，世界！这是一个测试".repeat(10);
        let parts = build_message_parts(&text, EncodingMode::Ucs2, 2).unwrap();
        assert!(parts.len() > 1);
        // SMSC 通常只回显前 20 字节：UDH(6) + 14 字节 = 7 个汉字
        let echo = &parts[0].payload[..20];

        let frame = receipt_frame(9, 8, echo);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm {
                esm_class,
                data_coding,
                message,
                ..
            } => {
                let decoded = decode_deliver(esm_class, data_coding, &message);
                let (_, suffix) = decoded.split_once("text:").unwrap();
                assert_eq!(suffix, "你好，世界！这");
            }
            _ => panic!("应为 DeliverSm"),
        }
    }

    #[test]
    fn deliver_summary_reports_encoding_and_segment() {
        // 单段普通下行：只显示编码
        assert_eq!(deliver_summary(0, 0, b"Hello"), "GSM7");
        assert_eq!(deliver_summary(0, 8, &to_ucs2("你好")), "UCS2");

        // 多段 UCS2 状态报告：UDH 位于 text: 回显内容开头
        let text = "你好，世界！这是一个测试".repeat(10);
        let parts = build_message_parts(&text, EncodingMode::Ucs2, 2).unwrap();
        let frame = receipt_frame(11, 8, &parts[0].payload[..20]);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm {
                esm_class,
                data_coding,
                message,
                ..
            } => {
                assert_eq!(
                    deliver_summary(esm_class, data_coding, &message),
                    "UCS2, 段1/2 ref=2"
                );
            }
            _ => panic!("应为 DeliverSm"),
        }
    }

    #[test]
    fn delivery_receipt_multipart_gsm7_tail_skips_udh() {
        // 多段 GSM-7：UDH 打包在 septet 流首，需跳过 7 个 septet
        let text = "a".repeat(200);
        let parts = build_message_parts(&text, EncodingMode::Gsm7, 3).unwrap();
        assert_eq!(parts.len(), 2);

        let frame = receipt_frame(10, 0, &parts[0].payload);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm {
                esm_class,
                data_coding,
                message,
                ..
            } => {
                let decoded = decode_deliver(esm_class, data_coding, &message);
                let (_, suffix) = decoded.split_once("text:").unwrap();
                assert_eq!(suffix, "a".repeat(153));
            }
            _ => panic!("应为 DeliverSm"),
        }
    }

    #[test]
    fn delivery_receipt_ucs2_text_tail_is_decoded() {
        // UCS2 短信的状态报告：头部是 ASCII，text: 后回显原始 UCS2 字节
        let original = "你好世界";
        let mut sm = b"id:781729632167657472 sub:001 dlvrd:001 stat:DELIVRD err:null text:".to_vec();
        sm.extend_from_slice(&to_ucs2(original));

        let mut body = Vec::new();
        put_coctet(&mut body, ""); // service_type
        body.extend_from_slice(&[0, 0]);
        put_coctet(&mut body, "639081000002");
        body.extend_from_slice(&[1, 1]);
        put_coctet(&mut body, ""); // destination_addr
        body.push(0x04); // esm_class: SMSC Delivery Receipt
        body.extend_from_slice(&[0, 0]);
        put_coctet(&mut body, ""); // schedule_delivery_time
        put_coctet(&mut body, ""); // validity_period
        body.push(1);
        body.push(0);
        body.push(8); // data_coding = UCS2
        body.push(0);
        body.push(sm.len() as u8);
        body.extend_from_slice(&sm);

        let frame = pdu(DELIVER_SM, 0, 6, body);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm {
                esm_class,
                data_coding,
                message,
                ..
            } => {
                let text = decode_deliver(esm_class, data_coding, &message);
                assert!(text.starts_with("id:781729632167657472"));
                assert!(text.ends_with(original), "实际: {text}");
            }
            _ => panic!("应为 DeliverSm"),
        }
    }

    #[test]
    fn delivery_receipt_packed_text_tail_is_decoded() {
        // 部分 SMSC 在 text: 后回显原始短信的 GSM-7 打包字节
        let original = "Hello world from SMPP test";
        let mut packed = Vec::new();
        pack_codes(&gsm7_codes(original).unwrap(), 0, &mut packed);

        let header = b"id:781713242190774272 sub:001 dlvrd:001 stat:DELIVRD err:null text:"
            .to_vec();
        let mut sm = header.clone();
        sm.extend_from_slice(&packed);

        let mut body = Vec::new();
        put_coctet(&mut body, ""); // service_type
        body.extend_from_slice(&[0, 0]);
        put_coctet(&mut body, "639081000002");
        body.extend_from_slice(&[1, 1]);
        put_coctet(&mut body, ""); // destination_addr
        body.push(0x04); // esm_class: SMSC Delivery Receipt
        body.extend_from_slice(&[0, 0]);
        put_coctet(&mut body, ""); // schedule_delivery_time
        put_coctet(&mut body, ""); // validity_period
        body.push(1);
        body.push(0);
        body.push(0); // data_coding = GSM 7-bit
        body.push(0);
        body.push(sm.len() as u8);
        body.extend_from_slice(&sm);

        let frame = pdu(DELIVER_SM, 0, 5, body);
        match decode(&frame).unwrap() {
            Pdu::DeliverSm {
                esm_class,
                data_coding,
                message,
                ..
            } => {
                let text = decode_deliver(esm_class, data_coding, &message);
                assert!(text.starts_with("id:781713242190774272"));
                assert!(text.ends_with(original), "实际: {text}");
                assert!(!text.contains('\u{FFFD}'));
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
        let f = encode_query_sm(
            5,
            &QuerySm {
                message_id: "abc".into(),
                src_ton: 1,
                src_npi: 1,
                src: "8613800".into(),
            },
        );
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
            Pdu::QuerySmResp {
                status,
                seq,
                message_id,
                final_date,
                message_state,
                ..
            } => {
                assert_eq!(
                    (
                        status,
                        seq,
                        message_id.as_str(),
                        final_date.as_str(),
                        message_state
                    ),
                    (0, 5, "abc", "20261127000000", 2)
                );
            }
            _ => panic!("应为 QuerySmResp"),
        }
    }

    #[test]
    fn data_sm_with_payload_tlv() {
        let f = encode_data_sm(
            9,
            &DataSm {
                src_ton: 5,
                src_npi: 0,
                src: "SMSC".into(),
                dst_ton: 1,
                dst_npi: 1,
                dst: "123".into(),
                esm_class: 0x01,
                registered_delivery: 1,
                data_coding: 8,
                payload: vec![0x41, 0x42],
            },
        );
        let (_, id, _, _) = header_of(&f);
        assert_eq!(id, DATA_SM);
        // body 尾部：esm_class=0x01、registered_delivery=0x01、data_coding=0x08
        assert_eq!(&f[f.len() - 9..f.len() - 6], &[0x01, 0x01, 0x08]);
        assert_eq!(&f[f.len() - 6..], &[0x04, 0x24, 0x00, 0x02, 0x41, 0x42]);
        // 响应
        let mut body = Vec::new();
        put_coctet(&mut body, "mid1");
        let resp = pdu(DATA_SM_RESP, 0, 9, body);
        match decode(&resp).unwrap() {
            Pdu::DataSmResp {
                status,
                seq,
                message_id,
            } => {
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
        assert_eq!(
            bytes,
            [0xE8, 0x32, 0x9B, 0xFD, 0x46, 0x97, 0xD9, 0xEC, 0x37]
        );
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
        assert_eq!(&p1.payload[..6], &[0x05, 0x00, 0x03, 0x7B, 2, 1]);
        assert_eq!(p1.payload.len(), 140); // (7+153)*7 = 1120 bits
        let p2 = &parts[1];
        assert_eq!(&p2.payload[..6], &[0x05, 0x00, 0x03, 0x7B, 2, 2]);
    }

    #[test]
    fn gsm7_split_does_not_break_ext_pair() {
        // 152 个 'a' + €（2 septet）+ 152 个 'b'：€ 恰好横跨 153 边界
        let text = format!("{}€{}", "a".repeat(152), "b".repeat(152));
        let parts = build_message_parts(&text, EncodingMode::Gsm7, 1).unwrap();
        // € 不能被切开：part1 = a×152（140 字节），part2 = €+b×151（153 septet，140 字节），part3 = b×1
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].payload.len(), 140); // (7+152)*7 = 1113 bits
        assert_eq!(parts[1].payload.len(), 140); // (7+153)*7 = 1120 bits
        assert_eq!(parts[2].payload.len(), 7); // (7+1)*7 = 56 bits
    }

    #[test]
    fn ucs2_long_message_splits_with_udh() {
        let text = "中".repeat(120); // 120 units > 70
        let parts = build_message_parts(&text, EncodingMode::Ucs2, 9).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].data_coding, 8);
        assert_eq!(parts[0].payload.len(), 6 + 67 * 2);
        assert_eq!(&parts[0].payload[..6], &[0x05, 0x00, 0x03, 9, 2, 1]);
        assert_eq!(parts[1].payload.len(), 6 + (120 - 67) * 2);
    }

    #[test]
    fn ucs2_split_keeps_surrogate_pair_intact() {
        // 66 个 'a' + emoji（2 个 UTF-16 单元）+ 10 个 'b'：emoji 不能跨段
        let text = format!("{}😀{}", "a".repeat(66), "b".repeat(10));
        let parts = build_message_parts(&text, EncodingMode::Ucs2, 3).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].payload.len(), 6 + 66 * 2);
        assert_eq!(&parts[1].payload[6..10], &[0xD8, 0x3D, 0xDE, 0x00]);
    }

    #[test]
    fn ascii_payload_over_limit_is_rejected() {
        let ok = "a".repeat(MAX_USER_DATA_LEN);
        assert!(build_message_parts(&ok, EncodingMode::Ascii, 1).is_ok());
        let too_long = "a".repeat(MAX_USER_DATA_LEN + 1);
        assert!(build_message_parts(&too_long, EncodingMode::Ascii, 1).is_err());
        assert!(encode_message(&too_long, EncodingMode::Ascii).is_err());
    }

    #[test]
    fn segment_count_over_255_is_rejected() {
        // 153 septet/段，256 段已超出 8-bit 参考号的分段总数上限
        let text = "a".repeat(GSM7_PART_SEPTETS * 255 + 1);
        assert!(build_message_parts(&text, EncodingMode::Gsm7, 1).is_err());
    }

    #[test]
    fn submit_multi_roundtrip() {
        let f = encode_submit_multi(
            11,
            &SubmitMulti {
                dests: vec![(1, 1, "8613800138000".into()), (5, 0, "Abacus".into())],
                esm_class: 0,
                registered_delivery: 1,
                data_coding: 0,
                payload: b"Hi".to_vec(),
            },
        );
        let (len, id, _, seq) = header_of(&f);
        assert_eq!((len as usize, id, seq), (f.len(), SUBMIT_MULTI, 11));
        // number_of_dests（f[16] 为 service_type 的 NUL 结尾）
        assert_eq!(f[17], 2);
        // dest_flag(1) ton npi（f[16]=service_type NUL，f[17]=number_of_dests）
        assert_eq!(&f[18..21], &[1, 1, 1]);
        // 消息字段尾部：esm/pid/priority/schedule/validity/registered/replace/dc/default/sm_len + "Hi"
        assert_eq!(
            &f[f.len() - 12..],
            &[0, 0, 0, 0, 0, 1, 0, 0, 0, 2, b'H', b'i']
        );
        // 响应：message_id\0 + no_unsuccess + 1×(ton, npi, addr\0, error_status_code:4)
        let mut body = Vec::new();
        put_coctet(&mut body, "mid77");
        body.push(1); // no_unsuccess
        body.push(1); // ton
        body.push(1); // npi
        put_coctet(&mut body, "8613800138000");
        body.extend_from_slice(&0x0000_000Bu32.to_be_bytes()); // invalid dest flag
        let resp = pdu(SUBMIT_MULTI_RESP, 0, 11, body);
        match decode(&resp).unwrap() {
            Pdu::SubmitMultiResp {
                status,
                seq,
                message_id,
                unsuccess,
            } => {
                assert_eq!((status, seq, message_id.as_str()), (0, 11, "mid77"));
                assert_eq!(unsuccess, vec![(1, 1, "8613800138000".to_string(), 0x0B)]);
            }
            _ => panic!("应为 SubmitMultiResp"),
        }
    }

    #[test]
    fn submit_multi_resp_empty_body_tolerant() {
        // 失败响应可能无 body，不应导致会话被判定为协议错误
        let resp = pdu(SUBMIT_MULTI_RESP, 0x0000_0008, 12, Vec::new());
        match decode(&resp).unwrap() {
            Pdu::SubmitMultiResp {
                status,
                seq,
                message_id,
                unsuccess,
            } => {
                assert_eq!((status, seq, message_id.as_str()), (0x08, 12, ""));
                assert!(unsuccess.is_empty());
            }
            _ => panic!("应为 SubmitMultiResp"),
        }
    }

    #[test]
    fn broadcast_sm_layout() {
        let f = encode_broadcast_sm(
            21,
            &BroadcastSm {
                src_ton: 1,
                src_npi: 1,
                src: "10086".into(),
                data_coding: 8,
                payload: vec![0x4F, 0x60],
            },
        );
        let (len, id, _, seq) = header_of(&f);
        assert_eq!((len as usize, id, seq), (f.len(), BROADCAST_SM, 21));
        // body 前缀: service_type\0 message_id\0 ton npi src\0 prio sched\0 valid\0 dc default
        assert_eq!(&f[16..31], b"\0\0\x01\x0110086\0\x00\0\0\x08\x00");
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
            Pdu::BroadcastSmResp {
                status,
                seq,
                message_id,
            } => {
                assert_eq!((status, seq, message_id.as_str()), (0, 21, "bcid1"));
            }
            _ => panic!("应为 BroadcastSmResp"),
        }
    }
}
