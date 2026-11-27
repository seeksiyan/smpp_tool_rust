//! SMPP 会话客户端：TCP/TLS 连接、bind（TRX/TX/RX）、读写线程与心跳保活。

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::codec::{self, Pdu};

/// bind 模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BindMode {
    #[default]
    Trx,
    Tx,
    Rx,
}

/// 会话配置（password 仅在内存中使用，不落盘）
pub struct SmppConfig {
    pub host: String,
    pub port: u16,
    pub system_id: String,
    pub password: String,
    pub system_type: String,
    pub use_tls: bool,
    pub accept_invalid_certs: bool,
    pub bind_mode: BindMode,
    /// SMPP 协议版本
    pub version: codec::SmppVersion,
}

/// 会话 -> GUI 事件
pub enum SmppEvent {
    Bound,
    Disconnected(String),
    SubmitResp { seq: u32, status: u32, message_id: String },
    SubmitMultiResp {
        seq: u32,
        status: u32,
        message_id: String,
        /// 未成功地址: (ton, npi, addr, error_code)
        unsuccess: Vec<(u8, u8, String, u8)>,
    },
    QueryResp { seq: u32, status: u32, message_id: String, state: u8, final_date: String },
    CancelResp { seq: u32, status: u32, message_id: String },
    ReplaceResp { seq: u32, status: u32, message_id: String },
    DataResp { seq: u32, status: u32, message_id: String },
    BroadcastResp { seq: u32, status: u32, message_id: String },
    Deliver { src: String, dst: String, text: String },
    Log(String),
}

/// GUI -> 会话命令
enum SmppCommand {
    Submit(codec::SubmitSm, u32),
    SubmitMulti(codec::SubmitMulti, u32),
    DataSm(codec::DataSm, u32),
    QuerySm(codec::QuerySm, u32),
    CancelSm(codec::CancelSm, u32),
    ReplaceSm(codec::ReplaceSm, u32),
    BroadcastSm(codec::BroadcastSm, u32),
    Unbind,
}

/// 会话句柄（clone 后可在任意处发送命令）
#[derive(Clone)]
pub struct SmppHandle {
    cmd_tx: Sender<SmppCommand>,
    seq: Arc<AtomicU32>,
}

impl SmppHandle {
    fn next_seq(&self) -> u32 {
        self.seq.fetch_add(1, Ordering::SeqCst)
    }
    pub fn submit(&self, p: codec::SubmitSm) -> u32 {
        let seq = self.next_seq();
        let _ = self.cmd_tx.send(SmppCommand::Submit(p, seq));
        seq
    }
    pub fn submit_multi(&self, p: codec::SubmitMulti) -> u32 {
        let seq = self.next_seq();
        let _ = self.cmd_tx.send(SmppCommand::SubmitMulti(p, seq));
        seq
    }
    pub fn data_sm(&self, p: codec::DataSm) -> u32 {
        let seq = self.next_seq();
        let _ = self.cmd_tx.send(SmppCommand::DataSm(p, seq));
        seq
    }
    pub fn query_sm(&self, p: codec::QuerySm) -> u32 {
        let seq = self.next_seq();
        let _ = self.cmd_tx.send(SmppCommand::QuerySm(p, seq));
        seq
    }
    pub fn cancel_sm(&self, p: codec::CancelSm) -> u32 {
        let seq = self.next_seq();
        let _ = self.cmd_tx.send(SmppCommand::CancelSm(p, seq));
        seq
    }
    pub fn replace_sm(&self, p: codec::ReplaceSm) -> u32 {
        let seq = self.next_seq();
        let _ = self.cmd_tx.send(SmppCommand::ReplaceSm(p, seq));
        seq
    }
    pub fn broadcast_sm(&self, p: codec::BroadcastSm) -> u32 {
        let seq = self.next_seq();
        let _ = self.cmd_tx.send(SmppCommand::BroadcastSm(p, seq));
        seq
    }
    pub fn unbind(&self) {
        let _ = self.cmd_tx.send(SmppCommand::Unbind);
    }
}

/// 启动会话线程：连接并 bind，事件通过返回的 Receiver 异步送达 GUI。
pub fn spawn_session(cfg: SmppConfig) -> (SmppHandle, Receiver<SmppEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    let seq = Arc::new(AtomicU32::new(1));
    let seq2 = seq.clone();
    std::thread::spawn(move || run_session(cfg, cmd_rx, event_tx, seq2));
    (SmppHandle { cmd_tx, seq }, event_rx)
}

/// 统一的流抽象：TLS 时 TlsStream 无法 try_clone，改为共享互斥访问。
enum SessionStream {
    Plain(TcpStream),
    Tls(Box<native_tls::TlsStream<TcpStream>>),
}

impl SessionStream {
    fn set_read_timeout(&mut self, d: Option<Duration>) -> std::io::Result<()> {
        match self {
            SessionStream::Plain(s) => s.set_read_timeout(d),
            SessionStream::Tls(s) => s.get_mut().set_read_timeout(d),
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            SessionStream::Plain(s) => s.read(buf),
            SessionStream::Tls(s) => s.read(buf),
        }
    }
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
        let s: &mut dyn Write = match self {
            SessionStream::Plain(s) => s,
            SessionStream::Tls(s) => s,
        };
        s.write_all(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        let s: &mut dyn Write = match self {
            SessionStream::Plain(s) => s,
            SessionStream::Tls(s) => s,
        };
        s.flush()
    }
    fn shutdown(&mut self) {
        let inner: &mut TcpStream = match self {
            SessionStream::Plain(s) => s,
            SessionStream::Tls(s) => s.get_mut(),
        };
        let _ = inner.shutdown(std::net::Shutdown::Both);
    }
}

type SharedStream = Arc<Mutex<SessionStream>>;

enum ReadError {
    Timeout,
    Io(String),
    Eof,
}

/// 按.command_length 切帧读取（容忍 TCP 分包）。共享锁上用短超时轮询，
/// 避免读线程长期持锁导致写线程饿死。
fn read_frame(
    shared: &SharedStream,
    deadline: Option<Instant>,
    buf: &mut Vec<u8>,
) -> Result<Vec<u8>, ReadError> {
    loop {
        if buf.len() >= 4 {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            if !(16..=65535).contains(&len) {
                return Err(ReadError::Io(format!("非法 PDU 长度: {len}")));
            }
            if buf.len() >= len {
                return Ok(buf.drain(..len).collect());
            }
        }
        let mut tmp = [0u8; 4096];
        let res = {
            let mut g = shared.lock().unwrap();
            let _ = g.set_read_timeout(Some(Duration::from_millis(100)));
            g.read(&mut tmp)
        };
        match res {
            Ok(0) => return Err(ReadError::Eof),
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                if deadline.is_some_and(|d| Instant::now() > d) {
                    return Err(ReadError::Timeout);
                }
            }
            Err(e) => return Err(ReadError::Io(format!("读取失败: {e}"))),
        }
    }
}

fn write_pdu(shared: &SharedStream, frame: &[u8]) -> Result<(), String> {
    let mut g = shared.lock().unwrap();
    g.write_all(frame)
        .and_then(|_| g.flush())
        .map_err(|e| format!("发送失败: {e}"))
}

fn shutdown_stream(shared: &SharedStream) {
    let mut g = shared.lock().unwrap();
    g.shutdown();
}

fn run_session(
    cfg: SmppConfig,
    cmd_rx: Receiver<SmppCommand>,
    event_tx: Sender<SmppEvent>,
    seq: Arc<AtomicU32>,
) {
    let closed = Arc::new(AtomicBool::new(false));
    // 连接
    let addrs: Vec<_> = match (cfg.host.as_str(), cfg.port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(e) => {
            notify(&event_tx, &closed, format!("地址解析失败: {e}"));
            return;
        }
    };
    let tcp = match addrs
        .iter()
        .find_map(|a| TcpStream::connect_timeout(a, Duration::from_secs(10)).ok())
    {
        Some(s) => s,
        None => {
            notify(&event_tx, &closed, format!("连接失败: {}:{}", cfg.host, cfg.port));
            return;
        }
    };
    let shared: SharedStream = if cfg.use_tls {
        let mut builder = native_tls::TlsConnector::builder();
        if cfg.accept_invalid_certs {
            builder.danger_accept_invalid_certs(true);
        }
        let connector = match builder.build() {
            Ok(c) => c,
            Err(e) => {
                notify(&event_tx, &closed, format!("初始化 TLS 失败: {e}"));
                return;
            }
        };
        match connector.connect(&cfg.host, tcp) {
            Ok(tls) => Arc::new(Mutex::new(SessionStream::Tls(Box::new(tls)))),
            Err(e) => {
                notify(&event_tx, &closed, format!("TLS 握手失败: {e}"));
                return;
            }
        }
    } else {
        let s = tcp;
        let _ = s.set_nodelay(true);
        Arc::new(Mutex::new(SessionStream::Plain(s)))
    };

    // bind
    let bind_id = match cfg.bind_mode {
        BindMode::Trx => codec::BIND_TRANSCEIVER,
        BindMode::Tx => codec::BIND_TRANSMITTER,
        BindMode::Rx => codec::BIND_RECEIVER,
    };
    let bind_seq = seq.fetch_add(1, Ordering::SeqCst);
    let bind_frame =
        codec::encode_bind(bind_id, bind_seq, &cfg.system_id, &cfg.password, &cfg.system_type, cfg.version);
    if let Err(e) = write_pdu(&shared, &bind_frame) {
        notify(&event_tx, &closed, e);
        return;
    }
    let mut bind_buf = Vec::new();
    match read_frame(&shared, Some(Instant::now() + Duration::from_secs(10)), &mut bind_buf) {
        Ok(frame) => match codec::decode(&frame) {
            Ok(Pdu::BindResp { status: 0, system_id, .. }) => {
                let _ = event_tx.send(SmppEvent::Log(format!(
                    "已绑定 ({}): {} ({})",
                    match cfg.bind_mode { BindMode::Trx => "TRX", BindMode::Tx => "TX", BindMode::Rx => "RX" },
                    system_id, cfg.host
                )));
                let _ = event_tx.send(SmppEvent::Bound);
            }
            Ok(Pdu::BindResp { status, .. }) => {
                notify(
                    &event_tx,
                    &closed,
                    format!("bind 失败: 0x{status:08X} ({})", codec::status_desc(status)),
                );
                return;
            }
            Ok(_) => {
                notify(&event_tx, &closed, "bind 响应类型异常".into());
                return;
            }
            Err(e) => {
                notify(&event_tx, &closed, format!("bind 响应解析失败: {e}"));
                return;
            }
        },
        Err(ReadError::Io(e)) => {
            notify(&event_tx, &closed, format!("bind 失败: {e}"));
            return;
        }
        Err(ReadError::Eof) => {
            notify(&event_tx, &closed, "bind 时连接被关闭".into());
            return;
        }
        Err(ReadError::Timeout) => {
            notify(&event_tx, &closed, "bind 响应超时".into());
            return;
        }
    }

    // 读线程：持续收帧、回复 Resp、转发事件
    let r_shared = shared.clone();
    let r_event_tx = event_tx.clone();
    let r_closed = closed.clone();
    let reader_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut last_inbound = Instant::now();
        loop {
            match read_frame(&r_shared, None, &mut buf) {
                Ok(frame) => {
                    last_inbound = Instant::now();
                    match codec::decode(&frame) {
                        Ok(Pdu::DeliverSm { seq, src, dst, data_coding, message }) => {
                            let text = codec::decode_message(data_coding, &message);
                            let _ = r_event_tx.send(SmppEvent::Deliver { src, dst, text });
                            let resp = codec::encode_deliver_sm_resp(seq, 0, "");
                            let _ = write_pdu(&r_shared, &resp);
                        }
                        Ok(Pdu::EnquireLink { seq }) => {
                            let resp = codec::encode_enquire_link_resp(seq);
                            let _ = write_pdu(&r_shared, &resp);
                        }
                        Ok(Pdu::Unbind { seq }) => {
                            let resp = codec::encode_unbind_resp(seq);
                            let _ = write_pdu(&r_shared, &resp);
                            r_closed.store(true, Ordering::SeqCst);
                            let _ = r_event_tx.send(SmppEvent::Disconnected("对端已解绑".into()));
                            shutdown_stream(&r_shared);
                            break;
                        }
                        Ok(Pdu::SubmitSmResp { seq, status, message_id }) => {
                            if status != 0 {
                                // 失败响应附原始 PDU hex，便于定位网关返回内容
                                let _ = r_event_tx.send(SmppEvent::Log(format!(
                                    "失败响应 hex: {}",
                                    hex_of(&frame)
                                )));
                            }
                            let _ = r_event_tx.send(SmppEvent::SubmitResp { seq, status, message_id });
                        }
                        Ok(Pdu::SubmitMultiResp { seq, status, message_id, unsuccess }) => {
                            let _ = r_event_tx.send(SmppEvent::SubmitMultiResp { seq, status, message_id, unsuccess });
                        }
                        Ok(Pdu::QuerySmResp { seq, status, message_id, final_date, message_state, .. }) => {
                            let _ = r_event_tx.send(SmppEvent::QueryResp {
                                seq, status, message_id, state: message_state, final_date,
                            });
                        }
                        Ok(Pdu::CancelSmResp { seq, status, message_id }) => {
                            let _ = r_event_tx.send(SmppEvent::CancelResp { seq, status, message_id });
                        }
                        Ok(Pdu::ReplaceSmResp { seq, status, message_id }) => {
                            let _ = r_event_tx.send(SmppEvent::ReplaceResp { seq, status, message_id });
                        }
                        Ok(Pdu::DataSmResp { seq, status, message_id }) => {
                            let _ = r_event_tx.send(SmppEvent::DataResp { seq, status, message_id });
                        }
                        Ok(Pdu::BroadcastSmResp { seq, status, message_id }) => {
                            let _ = r_event_tx.send(SmppEvent::BroadcastResp { seq, status, message_id });
                        }
                        Ok(Pdu::BindResp { status, seq, .. }) => {
                            let _ = r_event_tx.send(SmppEvent::Log(format!(
                                "bind_resp seq={seq} status=0x{status:08X}"
                            )));
                        }
                        Ok(Pdu::EnquireLinkResp) => {
                            let _ = r_event_tx.send(SmppEvent::Log("心跳响应".into()));
                        }
                        Ok(Pdu::UnbindResp) => {}
                        Err(e) => {
                            r_closed.store(true, Ordering::SeqCst);
                            let _ = r_event_tx.send(SmppEvent::Disconnected(format!("协议错误: {e}")));
                            shutdown_stream(&r_shared);
                            break;
                        }
                    }
                }
                Err(ReadError::Timeout) => {
                    if last_inbound.elapsed() > Duration::from_secs(60) {
                        r_closed.store(true, Ordering::SeqCst);
                        let _ = r_event_tx.send(SmppEvent::Disconnected("心跳超时（60s 无响应）".into()));
                        shutdown_stream(&r_shared);
                        break;
                    }
                }
                Err(ReadError::Eof) => {
                    if !r_closed.load(Ordering::SeqCst) {
                        r_closed.store(true, Ordering::SeqCst);
                        let _ = r_event_tx.send(SmppEvent::Disconnected("连接被对端关闭".into()));
                    }
                    break;
                }
                Err(ReadError::Io(e)) => {
                    if !r_closed.load(Ordering::SeqCst) {
                        r_closed.store(true, Ordering::SeqCst);
                        let _ = r_event_tx.send(SmppEvent::Disconnected(e));
                    }
                    break;
                }
            }
        }
    });

    // 写线程（本线程）：处理 UI 命令 + 空闲心跳
    loop {
        match cmd_rx.recv_timeout(Duration::from_secs(15)) {
            Ok(SmppCommand::Submit(p, cmd_seq)) => {
                let log = format!("已发送 SubmitSM seq={cmd_seq} dst={} len={}", p.dst, p.payload.len());
                if send_and_log(&shared, &event_tx, &closed, codec::encode_submit_sm(cmd_seq, &p), log) {
                    break;
                }
            }
            Ok(SmppCommand::SubmitMulti(p, cmd_seq)) => {
                let log = format!(
                    "已发送 SubmitMulti seq={cmd_seq} dests={} len={}",
                    p.dests.len(),
                    p.payload.len()
                );
                if send_and_log(&shared, &event_tx, &closed, codec::encode_submit_multi(cmd_seq, &p), log) {
                    break;
                }
            }
            Ok(SmppCommand::DataSm(p, cmd_seq)) => {
                let log = format!("已发送 DataSM seq={cmd_seq} dst={}", p.dst);
                if send_and_log(&shared, &event_tx, &closed, codec::encode_data_sm(cmd_seq, &p), log) {
                    break;
                }
            }
            Ok(SmppCommand::QuerySm(p, cmd_seq)) => {
                let log = format!("已发送 QuerySM seq={cmd_seq} id={}", p.message_id);
                if send_and_log(&shared, &event_tx, &closed, codec::encode_query_sm(cmd_seq, &p), log) {
                    break;
                }
            }
            Ok(SmppCommand::CancelSm(p, cmd_seq)) => {
                let log = format!("已发送 CancelSM seq={cmd_seq} id={}", p.message_id);
                if send_and_log(&shared, &event_tx, &closed, codec::encode_cancel_sm(cmd_seq, &p), log) {
                    break;
                }
            }
            Ok(SmppCommand::ReplaceSm(p, cmd_seq)) => {
                let log = format!("已发送 ReplaceSM seq={cmd_seq} id={}", p.message_id);
                if send_and_log(&shared, &event_tx, &closed, codec::encode_replace_sm(cmd_seq, &p), log) {
                    break;
                }
            }
            Ok(SmppCommand::BroadcastSm(p, cmd_seq)) => {
                let log = format!(
                    "已发送 BroadcastSM seq={cmd_seq} src={} len={}",
                    p.src,
                    p.payload.len()
                );
                if send_and_log(&shared, &event_tx, &closed, codec::encode_broadcast_sm(cmd_seq, &p), log) {
                    break;
                }
            }
            Ok(SmppCommand::Unbind) => {
                let unbind_seq = seq.fetch_add(1, Ordering::SeqCst);
                let frame = codec::encode_unbind(unbind_seq);
                let _ = write_pdu(&shared, &frame);
                notify(&event_tx, &closed, "已断开".into());
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let ping_seq = seq.fetch_add(1, Ordering::SeqCst);
                if write_pdu(&shared, &codec::encode_enquire_link(ping_seq)).is_err() {
                    notify(&event_tx, &closed, "连接中断".into());
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                notify(&event_tx, &closed, "会话句柄已丢弃".into());
                break;
            }
        }
        if closed.load(Ordering::SeqCst) {
            break;
        }
    }
    shutdown_stream(&shared);
    let _ = reader_thread.join();
}

/// 发送一帧命令 PDU；失败则通知断开并返回 true 表示应退出写循环。
fn send_and_log(
    shared: &SharedStream,
    event_tx: &Sender<SmppEvent>,
    closed: &AtomicBool,
    frame: Vec<u8>,
    log: String,
) -> bool {
    match write_pdu(shared, &frame) {
        Ok(()) => {
            let _ = event_tx.send(SmppEvent::Log(log));
            // 附带原始 PDU hex（截断），便于与服务方对照排查
            let _ = event_tx.send(SmppEvent::Log(format!("PDU: {}", hex_of(&frame))));
            false
        }
        Err(e) => {
            notify(event_tx, closed, e);
            true
        }
    }
}

/// 原始字节 hex（最多 64 字节，超出省略）
fn hex_of(bytes: &[u8]) -> String {
    let n = bytes.len().min(64);
    let mut s = bytes[..n].iter().fold(String::new(), |acc, b| {
        acc + &format!("{b:02X} ")
    });
    if bytes.len() > n {
        s.push_str(&format!("…（共 {} 字节）", bytes.len()));
    }
    s.trim_end().to_string()
}

fn notify(event_tx: &Sender<SmppEvent>, closed: &AtomicBool, msg: String) {
    if !closed.swap(true, Ordering::SeqCst) {
        let _ = event_tx.send(SmppEvent::Disconnected(msg));
    }
}
