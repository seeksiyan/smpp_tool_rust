//! 设计系统：色板、字体层级、间距/圆角规范，以及统一状态的通用控件。

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, StrokeKind,
};

// ---------- 色板 ----------
/// 应用底色（衬托白色卡片）
pub const BG: Color32 = Color32::from_rgb(0xF4, 0xF6, 0xF9);
/// 卡片/面板底色
pub const SURFACE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 弱底色（次级容器、统计块）
pub const SURFACE_SOFT: Color32 = Color32::from_rgb(0xF7, 0xF9, 0xFC);
/// 悬停底色
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0xEE, 0xF2, 0xF8);
/// 常规描边
pub const BORDER: Color32 = Color32::from_rgb(0xE4, 0xE9, 0xF0);
/// 控件描边
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xCE, 0xD6, 0xE3);
/// 主要文字
pub const TEXT: Color32 = Color32::from_rgb(0x0F, 0x17, 0x2A);
/// 次要文字
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x47, 0x55, 0x67);
/// 说明文字
pub const MUTED: Color32 = Color32::from_rgb(0x66, 0x70, 0x85);
/// 禁用文字
pub const DISABLED_TEXT: Color32 = Color32::from_rgb(0x98, 0xA2, 0xB3);

pub const ACCENT: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x1D, 0x4E, 0xD8);
pub const ACCENT_ACTIVE: Color32 = Color32::from_rgb(0x1A, 0x44, 0xBF);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0xEC, 0xF2, 0xFF);
pub const ACCENT_SOFT_HOVER: Color32 = Color32::from_rgb(0xDC, 0xE7, 0xFD);

pub const OK: Color32 = Color32::from_rgb(0x12, 0xB7, 0x6A);
pub const OK_TEXT: Color32 = Color32::from_rgb(0x06, 0x76, 0x47);
pub const OK_SOFT: Color32 = Color32::from_rgb(0xEC, 0xFD, 0xF3);
pub const WARN: Color32 = Color32::from_rgb(0xF7, 0x90, 0x09);
pub const WARN_TEXT: Color32 = Color32::from_rgb(0xB5, 0x47, 0x08);
pub const WARN_SOFT: Color32 = Color32::from_rgb(0xFF, 0xFA, 0xEB);
pub const DANGER: Color32 = Color32::from_rgb(0xF0, 0x44, 0x38);
pub const DANGER_TEXT: Color32 = Color32::from_rgb(0xB4, 0x23, 0x18);
pub const DANGER_SOFT: Color32 = Color32::from_rgb(0xFE, 0xF3, 0xF2);

// 日志控制台（深色专用配色）
pub const LOG_BG: Color32 = Color32::from_rgb(0x10, 0x15, 0x21);
pub const LOG_TEXT: Color32 = Color32::from_rgb(0xD5, 0xDB, 0xE5);
pub const LOG_MUTED: Color32 = Color32::from_rgb(0x8B, 0x94, 0xA7);
pub const LOG_OK: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
pub const LOG_SEND: Color32 = Color32::from_rgb(0x7D, 0xB7, 0xFF);
pub const LOG_ERROR: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x8A);
/// 日志：标签/徽章底色
pub const LOG_TAG_BG: Color32 = Color32::from_rgb(0x1C, 0x24, 0x33);
/// 日志：原始 PDU 十六进制文字
pub const LOG_PDU: Color32 = Color32::from_rgb(0x9F, 0xAD, 0xC4);
/// 日志：原始 PDU 底色
pub const LOG_PDU_BG: Color32 = Color32::from_rgb(0x17, 0x1E, 0x2B);
/// 日志：解析与 hex 之间的分隔符 ||
pub const LOG_PDU_SEP: Color32 = Color32::from_rgb(0xF7, 0x8F, 0xB2);
/// 日志：PDU 头 command_length
pub const LOG_HDR_LEN: Color32 = Color32::from_rgb(0xE8, 0xB4, 0x6E);
/// 日志：PDU 头 command_id
pub const LOG_HDR_CMD: Color32 = Color32::from_rgb(0x7D, 0xB7, 0xFF);
/// 日志：PDU 头 command_status
pub const LOG_HDR_STATUS: Color32 = Color32::from_rgb(0xC7, 0x92, 0xEA);
/// 日志：PDU 头 sequence_number
pub const LOG_HDR_SEQ: Color32 = Color32::from_rgb(0x6F, 0xD8, 0xD0);

// ---------- 规范 ----------
/// 卡片间距
pub const GAP: f32 = 4.0;
/// 卡片内边距
pub const CARD_PAD: i8 = 6;
pub const RADIUS_CARD: u8 = 12;
pub const RADIUS_CTRL: u8 = 8;
/// 标准控件高度
pub const CONTROL_H: f32 = 30.0;

const FAMILY_SEMIBOLD: &str = "ui-semibold";

/// 半粗字体家族（Segoe UI Variable 600 / 微软雅黑 Bold）
pub fn semibold() -> FontFamily {
    FontFamily::Name(Arc::from(FAMILY_SEMIBOLD))
}

// ---------- 安装 ----------
/// 安装字体、浅色主题与排版/间距规范
pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|style| {
        // 字体层级：标题 > 正文 > 按钮 > 说明 > 等宽
        style.text_styles = [
            (egui::TextStyle::Heading, FontId::new(16.0, semibold())),
            (
                egui::TextStyle::Body,
                FontId::new(13.0, FontFamily::Proportional),
            ),
            (
                egui::TextStyle::Button,
                FontId::new(13.0, FontFamily::Proportional),
            ),
            (
                egui::TextStyle::Small,
                FontId::new(11.0, FontFamily::Proportional),
            ),
            (
                egui::TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into();

        let v = &mut style.visuals;
        v.dark_mode = false;
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(RADIUS_CARD);
        v.menu_corner_radius = CornerRadius::same(10);
        v.window_shadow = Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(30),
        };
        v.popup_shadow = Shadow {
            offset: [0, 6],
            blur: 20,
            spread: 0,
            color: Color32::from_black_alpha(24),
        };
        v.extreme_bg_color = SURFACE;
        v.text_edit_bg_color = Some(SURFACE);
        v.faint_bg_color = SURFACE_SOFT;
        v.code_bg_color = SURFACE_SOFT;
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = WARN_TEXT;
        v.error_fg_color = DANGER_TEXT;
        v.weak_text_color = Some(MUTED);
        v.selection.bg_fill = ACCENT_SOFT_HOVER;
        v.selection.stroke = Stroke::new(1.0, ACCENT);

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = SURFACE;
        w.noninteractive.weak_bg_fill = SURFACE;
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.corner_radius = CornerRadius::same(RADIUS_CTRL);

        w.inactive.bg_fill = SURFACE;
        w.inactive.weak_bg_fill = SURFACE_SOFT;
        w.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
        w.inactive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
        w.inactive.corner_radius = CornerRadius::same(RADIUS_CTRL);

        w.hovered.bg_fill = SURFACE_HOVER;
        w.hovered.weak_bg_fill = ACCENT_SOFT;
        w.hovered.bg_stroke = Stroke::new(1.0, ACCENT_SOFT_HOVER);
        w.hovered.fg_stroke = Stroke::new(1.0, ACCENT);
        w.hovered.corner_radius = CornerRadius::same(RADIUS_CTRL);

        w.active.bg_fill = ACCENT_SOFT_HOVER;
        w.active.weak_bg_fill = ACCENT_SOFT_HOVER;
        w.active.bg_stroke = Stroke::new(1.0, ACCENT);
        w.active.fg_stroke = Stroke::new(1.0, ACCENT);
        w.active.corner_radius = CornerRadius::same(RADIUS_CTRL);
        w.open = w.hovered;

        // 间距规范：8pt 网格
        let sp = &mut style.spacing;
        sp.item_spacing = egui::vec2(10.0, 8.0);
        sp.button_padding = egui::vec2(12.0, 5.0);
        sp.interact_size = egui::vec2(40.0, CONTROL_H);
        sp.text_edit_width = 180.0;
        sp.combo_width = 96.0;
        sp.extra_text_line_spacing = 3.0;
        sp.scroll.bar_width = 6.0;
        sp.scroll.bar_inner_margin = 2.0;
        sp.scroll.bar_outer_margin = 2.0;
        sp.scroll.floating = true;

        // 过渡动效时长
        style.animation_time = 0.15;
    });
}

fn weight(wght: f32) -> egui::FontTweak {
    egui::FontTweak {
        coords: egui::epaint::text::VariationCoords::new([(b"wght", wght)]),
        ..Default::default()
    }
}

fn install_fonts(ctx: &egui::Context) {
    const FALLBACK_UI: &str = "Ubuntu-Light";

    let dir = Path::new("C:\\Windows\\Fonts");
    let read = |name: &str| std::fs::read(dir.join(name)).ok();
    let first = |names: &[&str]| names.iter().find_map(|name| read(name));

    let mut fonts = egui::FontDefinitions::default();

    // 正文字体：Segoe UI Variable（支持真实字重）→ Segoe UI → 内置字体
    let ui_face = if let Some(bytes) = read("SegUIVar.ttf") {
        fonts.font_data.insert(
            "ui".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes.clone()).tweak(weight(420.0))),
        );
        fonts.font_data.insert(
            "ui-semibold".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes).tweak(weight(600.0))),
        );
        "ui"
    } else if let Some(bytes) = read("segoeui.ttf") {
        let regular = Arc::new(egui::FontData::from_owned(bytes));
        fonts.font_data.insert("ui".to_owned(), regular.clone());
        let semibold = first(&["seguisb.ttf", "segoeuib.ttf"])
            .map(|bytes| Arc::new(egui::FontData::from_owned(bytes)))
            .unwrap_or(regular);
        fonts.font_data.insert("ui-semibold".to_owned(), semibold);
        "ui"
    } else {
        FALLBACK_UI
    };
    let semibold_face = if ui_face == "ui" {
        "ui-semibold"
    } else {
        FALLBACK_UI
    };

    // 中文字体：微软雅黑 → 黑体 → 等线，粗体单独加载
    let cjk = first(&["msyh.ttc", "simhei.ttf", "Deng.ttf"]).map(|bytes| {
        fonts.font_data.insert(
            "cjk".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        "cjk"
    });
    let cjk_bold = first(&["msyhbd.ttc", "Dengb.ttf"]).map(|bytes| {
        fonts.font_data.insert(
            "cjk-bold".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        "cjk-bold"
    });

    // 等宽字体：Cascadia Mono → Consolas → 内置 Hack
    let mono = first(&["CascadiaMono.ttf", "consola.ttf"]).map_or("Hack", |bytes| {
        fonts.font_data.insert(
            "mono".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        "mono"
    });

    let mut proportional = vec![ui_face.to_owned()];
    if let Some(c) = cjk {
        proportional.push(c.to_owned());
    }
    proportional.push(FALLBACK_UI.to_owned());
    proportional.push("egui-icons".to_owned());
    fonts
        .families
        .insert(FontFamily::Proportional, proportional);

    let mut monospace = vec![mono.to_owned()];
    if let Some(c) = cjk {
        monospace.push(c.to_owned());
    }
    monospace.push("Hack".to_owned());
    monospace.push("egui-icons".to_owned());
    fonts.families.insert(FontFamily::Monospace, monospace);

    let mut semibold_family = vec![semibold_face.to_owned()];
    if let Some(c) = cjk_bold.or(cjk) {
        semibold_family.push(c.to_owned());
    }
    semibold_family.push(FALLBACK_UI.to_owned());
    semibold_family.push("egui-icons".to_owned());
    fonts.families.insert(semibold(), semibold_family);

    ctx.set_fonts(fonts);
}

// ---------- 通用容器 ----------
/// 白色卡片：1px 描边 + 12px 圆角 + 极轻投影
pub fn card() -> egui::Frame {
    card_with_pad(CARD_PAD)
}

/// 指定内边距的卡片（用于折叠窄条等紧凑容器）
pub fn card_with_pad(pad: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(Margin::same(pad))
        .shadow(Shadow {
            offset: [0, 1],
            blur: 3,
            spread: 0,
            color: Color32::from_black_alpha(8),
        })
}

/// 卡片标题
pub fn title(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(
        egui::RichText::new(text)
            .font(FontId::new(14.5, semibold()))
            .color(TEXT)
            .line_height(Some(20.0)),
    )
}

/// 说明文字
pub fn caption(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(
        egui::RichText::new(text)
            .size(10.5)
            .color(MUTED)
            .line_height(Some(15.0)),
    )
}

/// 字段标签
pub fn label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(
        egui::RichText::new(text)
            .size(11.5)
            .color(TEXT_SECONDARY)
            .line_height(Some(16.0)),
    )
}

/// 表单网格中的标签（与输入框垂直居中；Grid 内不能直接 add_space）
pub fn form_label(ui: &mut egui::Ui, text: &str) {
    ui.vertical(|ui| {
        ui.add_space(6.0);
        label(ui, text);
    });
}

// ---------- 控件 ----------
/// 标准输入框（自带标签 + 内边距）
pub fn field(
    ui: &mut egui::Ui,
    label_text: &str,
    text: &mut String,
    hint: &str,
    secret: bool,
    width: f32,
) -> egui::Response {
    ui.vertical(|ui| {
        // label_text 为空时不渲染标题（绑定后收起配置项标题）
        if !label_text.is_empty() {
            label(ui, label_text);
            ui.add_space(2.0);
        }
        let mut edit = egui::TextEdit::singleline(text)
            .desired_width(width)
            .margin(Margin::symmetric(10, 6))
            .hint_text(hint);
        if secret {
            edit = edit.password(true);
        }
        ui.add(edit)
    })
    .inner
}

/// 按钮类型
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    /// 主操作（实心强调色）
    Primary,
    /// 次操作（白底描边）
    Secondary,
    /// 轻量操作（无底色）
    Ghost,
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    // 同时插值 alpha，避免"透明底色 → 实色"时出现黑色块
    Color32::from_rgba_unmultiplied(
        f(a.r(), b.r()),
        f(a.g(), b.g()),
        f(a.b(), b.b()),
        f(a.a(), b.a()),
    )
}

/// 带悬停/按下过渡与禁用态的按钮
pub fn button(
    ui: &mut egui::Ui,
    text: &str,
    kind: BtnKind,
    min_width: f32,
    enabled: bool,
) -> egui::Response {
    let font = FontId::new(13.0, semibold());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), TEXT);
    let height = if kind == BtnKind::Ghost { 28.0 } else { 32.0 };
    let padding = if kind == BtnKind::Ghost { 18.0 } else { 30.0 };
    let width = (galley.size().x + padding).max(min_width);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), sense);

    let hover = if enabled {
        ui.ctx()
            .animate_bool_with_time(resp.id, resp.hovered(), 0.12)
    } else {
        0.0
    };
    let pressed = enabled && resp.is_pointer_button_down_on();

    let (base, hover_bg, active_bg, fg, border) = if !enabled {
        (
            SURFACE_SOFT,
            SURFACE_SOFT,
            SURFACE_SOFT,
            DISABLED_TEXT,
            BORDER,
        )
    } else {
        match kind {
            BtnKind::Primary => (
                ACCENT,
                ACCENT_HOVER,
                ACCENT_ACTIVE,
                Color32::WHITE,
                Color32::TRANSPARENT,
            ),
            BtnKind::Secondary => (
                SURFACE,
                SURFACE_HOVER,
                ACCENT_SOFT,
                TEXT_SECONDARY,
                BORDER_STRONG,
            ),
            BtnKind::Ghost => (
                Color32::TRANSPARENT,
                SURFACE_HOVER,
                ACCENT_SOFT,
                TEXT_SECONDARY,
                Color32::TRANSPARENT,
            ),
        }
    };

    let bg = if pressed {
        active_bg
    } else {
        mix(base, hover_bg, hover)
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect(
            rect,
            CornerRadius::same(RADIUS_CTRL),
            bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }
    ui.painter()
        .text(rect.center(), egui::Align2::CENTER_CENTER, text, font, fg);

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// 分段页签：选中实心强调色，未选中悬停泛蓝
pub fn tabs(ui: &mut egui::Ui, labels: &[&str], selected: usize) -> Option<usize> {
    let enabled = ui.is_enabled();
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (i, label) in labels.iter().enumerate() {
            let font = FontId::new(12.5, semibold());
            let galley = ui
                .painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), TEXT);
            let size = egui::vec2(galley.size().x + 24.0, 28.0);
            let sense = if enabled {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            };
            let (rect, resp) = ui.allocate_exact_size(size, sense);
            let active = i == selected;
            let hover = if enabled {
                ui.ctx()
                    .animate_bool_with_time(resp.id, resp.hovered(), 0.12)
            } else {
                0.0
            };

            // 禁用态：选中项保留浅色底，未选中项灰化，明确"只读"
            let bg = if active {
                if enabled { ACCENT } else { ACCENT_SOFT }
            } else if enabled {
                mix(Color32::TRANSPARENT, ACCENT_SOFT, hover)
            } else {
                Color32::TRANSPARENT
            };
            if bg != Color32::TRANSPARENT {
                ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
            }
            let fg = if !enabled {
                if active { ACCENT } else { DISABLED_TEXT }
            } else if active {
                Color32::WHITE
            } else {
                mix(TEXT_SECONDARY, ACCENT, hover)
            };
            ui.painter()
                .text(rect.center(), egui::Align2::CENTER_CENTER, *label, font, fg);

            if resp.clicked() && enabled {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// 状态胶囊：圆点 + 文字（dot_alpha 用于连接中的呼吸动画）
pub fn status_pill(
    ui: &mut egui::Ui,
    text: &str,
    dot: Color32,
    bg: Color32,
    fg: Color32,
    dot_alpha: f32,
) -> egui::Response {
    let font = FontId::new(11.5, semibold());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), fg);
    let height = 24.0;
    let width = galley.size().x + 30.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());

    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    let alpha = (255.0 * dot_alpha.clamp(0.0, 1.0)).round() as u8;
    let dot_color = Color32::from_rgba_unmultiplied(dot.r(), dot.g(), dot.b(), alpha);
    ui.painter().circle_filled(
        egui::pos2(rect.left() + 10.0, rect.center().y),
        3.2,
        dot_color,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        fg,
    );
    resp
}

/// 轻量信息标签（描边胶囊）
pub fn chip(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let font = FontId::new(11.0, semibold());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), MUTED);
    let size = egui::vec2(galley.size().x + 16.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        SURFACE_SOFT,
        Stroke::new(1.0, BORDER),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        MUTED,
    );
    resp
}

/// 等宽信息标签（host:port 等）
pub fn chip_mono(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Monospace);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), TEXT_SECONDARY);
    let size = egui::vec2(galley.size().x + 16.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        SURFACE_SOFT,
        Stroke::new(1.0, BORDER),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        TEXT_SECONDARY,
    );
    resp
}

/// 统计块：数值 + 说明（单行紧凑标签）
pub fn stat(ui: &mut egui::Ui, value: &str, caption_text: &str) {
    egui::Frame::new()
        .fill(SURFACE_SOFT)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(
                    egui::RichText::new(value)
                        .font(FontId::new(12.0, semibold()))
                        .color(TEXT),
                );
                ui.label(egui::RichText::new(caption_text).size(10.0).color(MUTED));
            });
        });
}

/// 深色控制台内的小按钮
pub fn mini_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let font = FontId::new(10.5, semibold());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), LOG_TEXT);
    let size = egui::vec2(galley.size().x + 14.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let bg = Color32::from_rgba_unmultiplied(255, 255, 255, (18.0 * hover).round() as u8);
    let border = Color32::from_rgba_unmultiplied(255, 255, 255, 46);
    ui.painter().rect(
        rect,
        CornerRadius::same(5),
        bg,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        LOG_TEXT,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 细分隔线
pub fn divider(ui: &mut egui::Ui, space: f32) {
    ui.add_space(space);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, BORDER);
    ui.add_space(space);
}
