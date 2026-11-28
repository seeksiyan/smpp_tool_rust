//! GUI 主界面：当前版本展示、升级源配置、检查更新与结果展示。

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::smpp_ui::{SmppPersist, SmppUi};
use crate::theme::{self, BtnKind};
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

pub struct App {
    /// 检查更新弹窗是否打开
    show_upgrade: bool,
    /// 关于弹窗是否打开
    show_about: bool,
    smpp: SmppUi,
    status: Status,
    last_result: Option<CheckResult>,
    rx: Option<mpsc::Receiver<Result<CheckResult, String>>>,
    config_path: PathBuf,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let config_path = config_file();
        let (last_result, smpp_persist) = Config::load(&config_path)
            .map(|c| (c.last_result, c.smpp))
            .unwrap_or_default();
        App {
            show_upgrade: false,
            show_about: false,
            smpp: SmppUi::from_persist(smpp_persist),
            status: last_result
                .clone()
                .map(Status::Done)
                .unwrap_or(Status::Idle),
            last_result,
            rx: None,
            config_path,
        }
    }

    fn save_config(&self) {
        let cfg = Config {
            last_result: self.last_result.clone(),
            smpp: self.smpp.persist(),
        };
        if let Err(e) = cfg.save(&self.config_path) {
            eprintln!("保存配置失败: {e}");
        }
    }

    fn start_check(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.status = Status::Checking;
        std::thread::spawn(move || {
            let _ = tx.send(updater::check_github(updater::DEFAULT_REPO));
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
        egui::Frame::central_panel(ui.style())
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                self.poll_result();
                if self.smpp.take_dirty() {
                    self.save_config();
                }

                self.top_bar(ui);
                ui.add_space(theme::GAP);

                self.smpp.show(ui);

                // 检查更新 / 关于：居中模态 + 暗色遮罩
                if self.show_upgrade {
                    let keep = modal(ui, "upgrade_modal", |ui| self.show_upgrade_ui(ui));
                    if !keep {
                        self.show_upgrade = false;
                    }
                }
                if self.show_about {
                    let keep = modal(ui, "about_modal", |ui| self.show_about_ui(ui));
                    if !keep {
                        self.show_about = false;
                    }
                }
            });
    }
}

/// 居中模态弹窗：暗色遮罩 + 圆角卡片，返回 false 表示应关闭
fn modal(ui: &mut egui::Ui, id: &str, body: impl FnOnce(&mut egui::Ui)) -> bool {
    let modal = egui::Modal::new(egui::Id::unique(id))
        .backdrop_color(egui::Color32::from_black_alpha(90))
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE)
                .stroke(egui::Stroke::new(1.0, theme::BORDER))
                .corner_radius(egui::CornerRadius::same(14))
                .inner_margin(egui::Margin::same(20))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 36,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(48),
                }),
        )
        .show(ui.ctx(), |ui| body(ui));
    !modal.should_close()
}

impl App {
    /// 顶部栏：品牌 + 帮助菜单 + 右侧常驻连接状态
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(theme::SURFACE)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS_CARD))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .shadow(egui::epaint::Shadow {
                offset: [0, 1],
                blur: 3,
                spread: 0,
                color: egui::Color32::from_black_alpha(8),
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        egui::RichText::new("SMPP")
                            .font(egui::FontId::new(15.0, theme::semibold()))
                            .color(theme::ACCENT),
                    );
                    ui.label(
                        egui::RichText::new("Tool")
                            .font(egui::FontId::new(15.0, theme::semibold()))
                            .color(theme::TEXT),
                    );
                    ui.add_space(4.0);
                    ui.menu_button("帮助", |ui| {
                        if ui.button("检查更新").clicked() {
                            self.show_upgrade = true;
                        }
                        if ui.button("关于").clicked() {
                            self.show_about = true;
                        }
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.smpp.header_status(ui);
                    });
                });
            });
    }
}

impl App {
    fn show_upgrade_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.set_width(440.0);

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("检查更新")
                        .font(egui::FontId::new(17.0, theme::semibold()))
                        .color(theme::TEXT)
                        .line_height(Some(23.0)),
                );
                theme::caption(ui, &format!("当前版本 v{}", updater::CURRENT_VERSION));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if theme::button(ui, "关闭", BtnKind::Ghost, 0.0, true).clicked() {
                    self.show_upgrade = false;
                }
            });
        });
        theme::divider(ui, 10.0);

        let checking = self.status == Status::Checking;
        let clicked = theme::button(ui, "检查更新", BtnKind::Primary, 108.0, !checking).clicked();
        if clicked {
            self.start_check();
            ctx.request_repaint();
        }
        ui.add_space(12.0);

        // 结果卡片：按状态区分底色与文案颜色
        let (bg, fg) = match &self.status {
            Status::Done(r) if r.update_available => (theme::WARN_SOFT, theme::WARN_TEXT),
            Status::Done(_) => (theme::OK_SOFT, theme::OK_TEXT),
            Status::Error(_) => (theme::DANGER_SOFT, theme::DANGER_TEXT),
            _ => (theme::SURFACE_SOFT, theme::TEXT_SECONDARY),
        };
        egui::Frame::new()
            .fill(bg)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &self.status {
                    Status::Idle => {
                        ui.label(
                            egui::RichText::new("尚未检查更新")
                                .size(12.0)
                                .color(theme::MUTED),
                        );
                    }
                    Status::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new("正在检查更新…")
                                    .size(12.0)
                                    .color(theme::TEXT_SECONDARY),
                            );
                        });
                    }
                    Status::Error(e) => {
                        ui.label(
                            egui::RichText::new(format!("检查失败：{e}"))
                                .size(12.0)
                                .color(fg),
                        );
                    }
                    Status::Done(r) => {
                        if r.update_available {
                            ui.label(
                                egui::RichText::new(format!(
                                    "发现新版本 v{}（当前 v{}）",
                                    r.latest, r.current
                                ))
                                .font(egui::FontId::new(12.5, theme::semibold()))
                                .color(fg),
                            );
                            ui.add_space(4.0);
                            if !r.url.is_empty() {
                                ui.hyperlink_to("前往下载", &r.url);
                            }
                            if !r.notes.is_empty() {
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(format!("更新说明：{}", r.notes))
                                        .size(12.0)
                                        .color(theme::TEXT_SECONDARY),
                                );
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(format!("已是最新版本 (v{})", r.latest))
                                    .size(12.0)
                                    .color(fg),
                            );
                        }
                    }
                }
            });
    }

    /// 关于页面：版本、能力概览、仓库与构建信息
    fn show_about_ui(&mut self, ui: &mut egui::Ui) {
        ui.set_width(440.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("关于")
                        .font(egui::FontId::new(17.0, theme::semibold()))
                        .color(theme::TEXT)
                        .line_height(Some(23.0)),
                );
                theme::caption(ui, &format!("SMPP Tool v{}", updater::CURRENT_VERSION));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if theme::button(ui, "关闭", BtnKind::Ghost, 0.0, true).clicked() {
                    self.show_about = false;
                }
            });
        });
        theme::divider(ui, 10.0);

        theme::label(ui, "SMPP 3.4 / 5.0 协议客户端测试工具");
        ui.add_space(6.0);
        for line in [
            "会话绑定：TRX / TX / RX",
            "提交类：SubmitSM、SubmitMulti、DataSM",
            "管理类：QuerySM、CancelSM、ReplaceSM、BroadcastSM",
            "负载测试：多连接压测、速率与指令统计",
            "升级检测：GitHub Releases 最新版本",
        ] {
            theme::caption(ui, &format!("· {line}"));
        }

        ui.add_space(8.0);
        let repo_url = format!("https://github.com/{}", updater::DEFAULT_REPO);
        ui.hyperlink_to("项目仓库", &repo_url);
        ui.add_space(4.0);
        theme::caption(ui, "构建：Rust + egui · 协议参考 SMPP v3.4 Issue 1.2");
    }
}
