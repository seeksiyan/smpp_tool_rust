//! GUI 主界面：当前版本展示、升级源配置、检查更新与结果展示。

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::smpp_ui::{SmppPersist, SmppUi};
use crate::updater::{self, CheckResult};

/// 检查状态（纯 UI 层状态）
#[derive(Debug, Clone, PartialEq)]
enum Status {
    Idle,
    Checking,
    Done(CheckResult),
    Error(String),
}

/// 本地持久化配置（与 exe 同目录的 config.json）
#[derive(Serialize, Deserialize, Default)]
struct Config {
    check_url: String,
    last_result: Option<CheckResult>,
    #[serde(default)]
    smpp: SmppPersist,
}

impl Config {
    fn load(path: &Path) -> Option<Config> {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).expect("配置序列化失败");
        std::fs::write(path, json)
    }
}

fn config_file() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("config.json")))
        .unwrap_or_else(|| PathBuf::from("config.json"))
}

fn default_check_url() -> String {
    "http://127.0.0.1:8080/update.example.json".to_string()
}

/// 加载系统中文字体，避免 egui 默认字体中文显示为方块。
fn install_cjk_font(ctx: &egui::Context) {
    const CANDIDATES: &[&str] = &["msyh.ttc", "simhei.ttf", "simsun.ttc"];
    for name in CANDIDATES {
        let path = PathBuf::from("C:\\Windows\\Fonts").join(name);
        if let Ok(bytes) = std::fs::read(&path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes).into());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts.families.entry(family).or_default().push("cjk".into());
            }
            ctx.set_fonts(fonts);
            return;
        }
    }
}

/// 定制浅色主题（对齐参考图）：白底、蓝色强调、浅灰说明与分隔、统一圆角。
fn install_theme(ctx: &egui::Context) {
    let accent = egui::Color32::from_rgb(0x25, 0x63, 0xEB);
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = egui::Color32::from_rgb(0xF7, 0xF8, 0xFA); // 窗口底（极浅灰，衬托白色栏）
        v.window_fill = egui::Color32::WHITE; // 弹出层背景
        v.extreme_bg_color = egui::Color32::WHITE; // 输入框白底
        v.faint_bg_color = egui::Color32::from_rgb(0xF3, 0xF4, 0xF6); // 弱底色（分隔/条纹）
        v.widgets.noninteractive.bg_fill = egui::Color32::WHITE;
        v.widgets.noninteractive.fg_stroke.color = egui::Color32::from_rgb(0x1F, 0x29, 0x37);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(0xF3, 0xF4, 0xF6);
        v.widgets.inactive.bg_stroke.color = egui::Color32::from_rgb(0xD1, 0xD5, 0xDB); // 输入框描边
        v.widgets.inactive.fg_stroke.color = egui::Color32::from_rgb(0x37, 0x41, 0x51);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(0xE8, 0xEC, 0xF3);
        v.widgets.hovered.bg_stroke.color = egui::Color32::from_rgb(0x93, 0xB4, 0xF8); // 悬停描边泛蓝
        v.widgets.active.bg_fill = egui::Color32::from_rgb(0xDB, 0xE2, 0xEE);
        v.widgets.active.bg_stroke.color = accent; // 聚焦描边为强调色
        v.widgets.hovered.fg_stroke.color = accent;
        v.widgets.active.fg_stroke.color = accent;
        v.selection.bg_fill = egui::Color32::from_rgb(0xD6, 0xE4, 0xFF);
        v.selection.stroke.color = accent;
        // 全部控件统一 6px 圆角
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.corner_radius = egui::CornerRadius::same(6);
        }
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 5.0);
    });
}

pub struct App {
    /// 检查更新弹窗是否打开
    show_upgrade: bool,
    smpp: SmppUi,
    check_url: String,
    status: Status,
    last_result: Option<CheckResult>,
    rx: Option<mpsc::Receiver<Result<CheckResult, String>>>,
    config_path: PathBuf,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_cjk_font(&cc.egui_ctx);
        install_theme(&cc.egui_ctx);
        let config_path = config_file();
        let (check_url, last_result, smpp_persist) = Config::load(&config_path)
            .map(|c| (c.check_url, c.last_result, c.smpp))
            .unwrap_or_default();
        let check_url = if check_url.is_empty() {
            default_check_url()
        } else {
            check_url
        };
        App {
            show_upgrade: false,
            smpp: SmppUi::from_persist(smpp_persist),
            check_url,
            status: last_result.clone().map(Status::Done).unwrap_or(Status::Idle),
            last_result,
            rx: None,
            config_path,
        }
    }

    fn save_config(&self) {
        let cfg = Config {
            check_url: self.check_url.clone(),
            last_result: self.last_result.clone(),
            smpp: self.smpp.persist(),
        };
        if let Err(e) = cfg.save(&self.config_path) {
            eprintln!("保存配置失败: {e}");
        }
    }

    fn start_check(&mut self) {
        let url = self.check_url.trim().to_string();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.status = Status::Checking;
        self.save_config();
        std::thread::spawn(move || {
            let res = if url.is_empty() {
                Err("升级源地址为空".to_string())
            } else {
                updater::check_update(&url)
            };
            let _ = tx.send(res);
        });
    }

    /// 后台线程结果回收到 UI 状态
    fn poll_result(&mut self) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Ok(result)) => {
                    self.last_result = Some(result.clone());
                    self.status = Status::Done(result);
                    self.rx = None;
                    self.save_config();
                }
                Ok(Err(e)) => {
                    self.status = Status::Error(e);
                    self.rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                    if self.status == Status::Checking {
                        self.status = Status::Error("内部通道异常关闭".to_string());
                    }
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // eframe 提供的 Ui 自身无背景色，用 central_panel 填充 panel_fill 底色
        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            self.poll_result();
            if self.smpp.take_dirty() {
                self.save_config();
            }

            // 顶部菜单栏：Help -> 检查更新；右侧常驻连接状态
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("Help", |ui| {
                    if ui.button("检查更新").clicked() {
                        self.show_upgrade = true;
                    }
                });
                self.smpp.header_status(ui);
            });
            ui.separator();

            self.smpp.show(ui);

            // 检查更新弹窗（open 标志先中转，避免与闭包借用自己的冲突）
            let mut open = self.show_upgrade;
            egui::Window::new("检查更新")
                .open(&mut open)
                .collapsible(false)
                .show(ui.ctx(), |ui| {
                    self.show_upgrade_ui(ui);
                });
            self.show_upgrade = open;
        });
    }
}

impl App {
    fn show_upgrade_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();

        ui.vertical_centered(|ui| {
            ui.heading(format!("SMPP Tool v{}", updater::CURRENT_VERSION));
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);

        ui.label("升级源地址 (返回 {version, url, notes} 的 JSON):");
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.check_url)
                    .hint_text("https://example.com/update.json"),
            );
            if edit.lost_focus() {
                self.save_config();
            }
            if ui
                .add_enabled(
                    self.status != Status::Checking,
                    egui::Button::new("检查更新"),
                )
                .clicked()
            {
                self.start_check();
                ctx.request_repaint();
            }
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);

        match &self.status {
            Status::Idle => {
                ui.weak("尚未检查更新");
            }
            Status::Checking => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("正在检查更新...");
                });
            }
            Status::Error(e) => {
                ui.colored_label(
                    egui::Color32::from_rgb(0xE5, 0x53, 0x53),
                    format!("检查失败: {e}"),
                );
            }
            Status::Done(r) => {
                if r.update_available {
                    ui.colored_label(
                        egui::Color32::from_rgb(0xE5, 0xA5, 0x00),
                        format!("发现新版本: v{}（当前 v{}）", r.latest, r.current),
                    );
                    if !r.url.is_empty() {
                        ui.hyperlink_to("前往下载", &r.url);
                    }
                    if !r.notes.is_empty() {
                        ui.label(format!("更新说明: {}", r.notes));
                    }
                } else {
                    ui.colored_label(
                        egui::Color32::from_rgb(0x4C, 0xAF, 0x50),
                        format!("已是最新版本 (v{})", r.latest),
                    );
                }
            }
        }
    }
}
