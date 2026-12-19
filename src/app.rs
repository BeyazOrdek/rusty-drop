use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, Layout, RichText, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use qrcode::{Color, QrCode};

use crate::server::{self, DropServer, ServerEvent, SharedFile};

const BG_WINDOW: Color32 = Color32::from_rgb(17, 18, 20);
const BG_BAR: Color32 = Color32::from_rgb(17, 18, 20);
const BG_CARD: Color32 = Color32::from_rgb(23, 24, 28);
const BG_CHIP: Color32 = Color32::from_rgb(32, 34, 40);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 40, 46);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 238, 242);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(138, 143, 152);
const ACCENT: Color32 = Color32::from_rgb(236, 238, 242);
const SUCCESS: Color32 = Color32::from_rgb(74, 222, 128);
const DANGER: Color32 = Color32::from_rgb(248, 113, 113);

struct ReceivedFile {
    path: PathBuf,
    size: u64,
}

pub struct RustyDropApp {
    server: Option<DropServer>,
    server_err: Option<String>,
    qr_tex: Option<TextureHandle>,
    rx: Receiver<ServerEvent>,
    shared: Vec<SharedFile>,
    received: Vec<ReceivedFile>,
    next_id: u64,
    toast: Option<String>,
}

impl RustyDropApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_theme(&cc.egui_ctx);
        let (tx, rx) = mpsc::channel();
        let (server, server_err) = match DropServer::start(tx, cc.egui_ctx.clone()) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(e)),
        };

        let qr_tex = server.as_ref().and_then(|s| build_qr_texture(&cc.egui_ctx, &s.url));

        Self {
            server,
            server_err,
            qr_tex,
            rx,
            shared: Vec::new(),
            received: Vec::new(),
            next_id: 1,
            toast: None,
        }
    }

    fn sync_shared(&self) {
        if let Some(s) = &self.server {
            s.set_shared_files(self.shared.clone());
        }
    }

    fn add_file(&mut self, path: PathBuf) {
        if !path.is_file() {
            return;
        }
        if self.shared.iter().any(|f| f.path == path) {
            return;
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("dosya")
            .to_string();
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let id = self.next_id;
        self.next_id += 1;
        self.shared.push(SharedFile {
            id,
            name,
            size,
            path,
        });
        self.sync_shared();
    }

    fn pick_files(&mut self) {
        if let Some(files) = rfd::FileDialog::new()
            .set_title("Telefona Gönderilecek Dosyaları Seç")
            .pick_files()
        {
            for f in files {
                self.add_file(f);
            }
        }
    }

    fn poll(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                ServerEvent::Received { path, size } => {
                    self.toast = Some(format!(
                        "✓ Alındı: {}",
                        path.file_name().and_then(|s| s.to_str()).unwrap_or("dosya")
                    ));
                    self.received.insert(0, ReceivedFile { path, size });
                }
                ServerEvent::Downloaded { name } => {
                    self.toast = Some(format!("↓ Telefona indirildi: {name}"));
                }
                ServerEvent::Error(e) => {
                    self.toast = Some(format!("✕ {e}"));
                }
            }
        }
    }

    fn render_top_bar(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::NONE
            .fill(BG_BAR)
            .inner_margin(egui::Margin::symmetric(16, 11))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE));

        egui::TopBottomPanel::top("top")
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    egui::Frame::NONE
                        .fill(ACCENT.linear_multiply(0.22))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(RichText::new("⇄").color(ACCENT).size(16.0).strong());
                        });
                    ui.label(
                        RichText::new("Rusty Drop")
                            .color(TEXT_PRIMARY)
                            .size(17.5)
                            .strong(),
                    );
                    ui.label(
                        RichText::new("Aynı Wi-Fi'de QR ile kablosuz paylaşım")
                            .color(TEXT_SECONDARY)
                            .size(12.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(s) = &self.server {
                            let dir = s.receive_dir.clone();
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("📁 Gelenler").size(12.0))
                                        .fill(BG_CHIP)
                                        .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                open_path(&dir);
                            }
                            egui::Frame::NONE
                                .fill(SUCCESS.linear_multiply(0.14))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("● {}:{}", s.ip, s.port))
                                            .color(SUCCESS)
                                            .size(11.0),
                                    );
                                });
                        }
                    });
                });
            });
    }

    fn render_qr_panel(&mut self, ui: &mut egui::Ui) {
        egui::Frame::NONE
            .fill(BG_CARD)
            .inner_margin(egui::Margin::same(16))
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .show(ui, |ui| {
                ui.set_width(220.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Telefonla Okut")
                            .color(TEXT_PRIMARY)
                            .size(14.0)
                            .strong(),
                    );
                    ui.add_space(10.0);
                    if let Some(tex) = &self.qr_tex {
                        ui.image((tex.id(), Vec2::splat(196.0)));
                    } else if let Some(err) = &self.server_err {
                        ui.label(RichText::new(err).color(DANGER).size(12.0));
                    }
                    ui.add_space(10.0);
                    if let Some(s) = &self.server {
                        let url = s.url.clone();
                        ui.label(RichText::new(&url).color(ACCENT).size(13.0).strong());
                        ui.add_space(6.0);
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Adresi Kopyala").size(12.0))
                                    .fill(BG_CHIP)
                                    .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                        {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(url);
                                self.toast = Some("Adres panoya kopyalandı".to_string());
                            }
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Telefon ve PC aynı Wi-Fi ağında olmalıdır.")
                            .color(TEXT_SECONDARY)
                            .size(11.0),
                    );
                });
            });
    }

    fn render_lists(&mut self, ui: &mut egui::Ui) {
        // Send (PC -> Phone)
        egui::Frame::NONE
            .fill(BG_CARD)
            .inner_margin(egui::Margin::same(14))
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("PC → Telefon (Gönder)")
                            .color(ACCENT)
                            .size(13.5)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("+ Dosya Ekle")
                                        .color(Color32::from_rgb(12, 16, 20))
                                        .size(12.0)
                                        .strong(),
                                )
                                .fill(ACCENT)
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                        {
                            self.pick_files();
                        }
                        if !self.shared.is_empty() && ui.small_button("Temizle").clicked() {
                            self.shared.clear();
                            self.sync_shared();
                        }
                    });
                });
                ui.add_space(8.0);

                if self.shared.is_empty() {
                    ui.label(
                        RichText::new("Dosyaları bu pencereye sürükleyip bırak veya '+ Dosya Ekle' de.")
                            .color(TEXT_SECONDARY)
                            .size(12.0),
                    );
                } else {
                    let mut remove_id: Option<u64> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("send_scroll")
                        .max_height(130.0)
                        .show(ui, |ui| {
                            for f in &self.shared {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&f.name).color(TEXT_PRIMARY).size(12.5).strong());
                                    ui.label(
                                        RichText::new(server::format_bytes(f.size))
                                            .color(TEXT_SECONDARY)
                                            .size(11.5),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("✕").clicked() {
                                            remove_id = Some(f.id);
                                        }
                                    });
                                });
                            }
                        });
                    if let Some(id) = remove_id {
                        self.shared.retain(|f| f.id != id);
                        self.sync_shared();
                    }
                }
            });

        ui.add_space(12.0);

        // Receive (Phone -> PC)
        egui::Frame::NONE
            .fill(BG_CARD)
            .inner_margin(egui::Margin::same(14))
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Telefon → PC (Gelen Dosyalar)")
                            .color(SUCCESS)
                            .size(13.5)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Downloads\\RustyDrop")
                                .color(TEXT_SECONDARY)
                                .size(11.0),
                        );
                    });
                });
                ui.add_space(8.0);

                if self.received.is_empty() {
                    ui.label(
                        RichText::new("Telefondan gönderilen dosyalar burada görünecek.")
                            .color(TEXT_SECONDARY)
                            .size(12.0),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("recv_scroll")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for f in &self.received {
                                let name = f
                                    .path
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("dosya");
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(name).color(TEXT_PRIMARY).size(12.5).strong());
                                    ui.label(
                                        RichText::new(server::format_bytes(f.size))
                                            .color(TEXT_SECONDARY)
                                            .size(11.5),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("📁 Göster").clicked() {
                                            reveal(&f.path);
                                        }
                                        if ui.small_button("▶ Aç").clicked() {
                                            open_path(&f.path);
                                        }
                                    });
                                });
                            }
                        });
                }
            });
    }
}

impl eframe::App for RustyDropApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            if let Some(p) = f.path {
                self.add_file(p);
            }
        }

        self.render_top_bar(ctx);

        let bottom = egui::Frame::NONE
            .fill(BG_BAR)
            .inner_margin(egui::Margin::symmetric(16, 7))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE));
        egui::TopBottomPanel::bottom("bottom")
            .frame(bottom)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(t) = &self.toast {
                        ui.label(RichText::new(t).color(ACCENT).size(12.0));
                    } else {
                        ui.label(
                            RichText::new("Sadece yerel ağda çalışır • Bulut sunucusu yok")
                                .color(TEXT_SECONDARY)
                                .size(11.5),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("Rustydex • Rusty Drop v0.1.0").color(TEXT_SECONDARY).size(11.0));
                    });
                });
            });

        let frame = egui::Frame::NONE
            .fill(BG_WINDOW)
            .inner_margin(egui::Margin::same(16));
        egui::CentralPanel::default()
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    self.render_qr_panel(ui);
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        self.render_lists(ui);
                    });
                });
            });
    }
}

fn build_qr_texture(ctx: &egui::Context, data: &str) -> Option<TextureHandle> {
    let code = QrCode::new(data.as_bytes()).ok()?;
    let width = code.width();
    let quiet = 4usize;
    let scale = 6usize;
    let total_modules = width + quiet * 2;
    let img_side = total_modules * scale;

    let mut pixels = vec![Color32::WHITE; img_side * img_side];
    for my in 0..width {
        for mx in 0..width {
            if code[(mx, my)] == Color::Dark {
                let px0 = (mx + quiet) * scale;
                let py0 = (my + quiet) * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        pixels[(py0 + dy) * img_side + (px0 + dx)] = Color32::from_rgb(18, 20, 26);
                    }
                }
            }
        }
    }

    let img = ColorImage {
        size: [img_side, img_side],
        pixels,
    };
    Some(ctx.load_texture("rusty_drop_qr", img, TextureOptions::NEAREST))
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_WINDOW;
    visuals.panel_fill = BG_BAR;
    visuals.widgets.inactive.bg_fill = BG_CHIP;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(56, 62, 78);
    visuals.widgets.active.bg_fill = Color32::from_rgb(68, 76, 96);
    visuals.selection.bg_fill = ACCENT.linear_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(visuals);
}

fn reveal(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(p) = path.parent() {
            let _ = Command::new("xdg-open").arg(p).spawn();
        }
    }
}

fn open_path(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}
