use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use rustedcolor_core::{ControllerState, MatrixMap, ModeFlags, RgbColor};
use rustedcolor_effects::{ZoneTarget, available_effects};
use rustedcolor_hardware_sync::{ColorStop, SyncZoneTarget};

use crate::gui_worker::{GuiWorker, apply_optimistic, touches_hardware};
use crate::icons;
use crate::ipc::{IpcClient, IpcRequest, IpcResponse, UiSnapshot};
use crate::theme::{
    AppTheme, Palette, apply_theme, card_frame, danger_btn, pill_badge, primary_btn, secondary_btn,
    success_btn,
};

/// What the pointer is doing on an LED strip this frame.
struct StripInteraction {
    /// LED under the pointer.
    hovered: Option<usize>,
    /// LED under the pointer while the button is down.
    pressed: Option<usize>,
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum Tab {
    Devices,
    Effects,
    HardwareSync,
    Profiles,
    SdkServer,
    Settings,
}

const PRESET_SWATCHES: &[(&str, [u8; 3])] = &[
    ("Crimson", [255, 36, 66]),
    ("Sunset", [255, 110, 20]),
    ("Amber", [255, 195, 0]),
    ("Emerald", [0, 230, 118]),
    ("Cyan", [0, 215, 255]),
    ("Cobalt", [40, 120, 255]),
    ("Violet", [145, 55, 255]),
    ("Magenta", [255, 0, 140]),
    ("White", [255, 255, 255]),
    ("Off", [0, 0, 0]),
];

pub struct RustedColorGui {
    client: IpcClient,
    snap: UiSnapshot,
    /// Runs hardware requests and the snapshot poll off the UI thread.
    worker: GuiWorker,
    next_seq: u64,
    /// Hardware requests queued but not yet reflected in a snapshot, shown optimistically.
    pending: Vec<(u64, IpcRequest)>,
    active_tab: Tab,
    theme: AppTheme,

    // Devices tab state
    selected_device: usize,
    selected_zone: Option<usize>,
    picker_rgb: [u8; 3],
    status_msg: String,
    /// Device and LED last painted in the current drag, to fill the gap up to the next one.
    last_paint: Option<(usize, usize)>,
    /// LED under the pointer on the last frame.
    hover_led: Option<usize>,

    // Effects tab state
    selected_effect_id: Option<u64>,
    add_effect_class: String,

    // Hardware Sync tab state
    selected_measure_id: Option<u64>,
    new_measure_name: String,

    // Profiles tab state
    new_profile_name: String,

    // Autostart settings state
    autostart_cfg: crate::autostart::AutostartConfig,
}

impl RustedColorGui {
    pub fn new(cc: &eframe::CreationContext<'_>, client: IpcClient) -> Self {
        icons::install_fonts(&cc.egui_ctx);

        let snap = match client.call(&IpcRequest::GetSnapshot) {
            Ok(IpcResponse::Snapshot(s)) => *s,
            _ => UiSnapshot::default(),
        };
        let theme = AppTheme::from_str(&snap.theme);
        apply_theme(&cc.egui_ctx, theme);

        let first_effect = snap.effects.first().map(|e| e.id);
        let first_measure = snap.measures.first().map(|m| m.id);

        let worker = GuiWorker::spawn(client.clone(), cc.egui_ctx.clone());

        Self {
            client,
            snap,
            worker,
            next_seq: 0,
            pending: Vec::new(),
            active_tab: Tab::Devices,
            theme,
            selected_device: 0,
            selected_zone: None,
            picker_rgb: [88, 166, 255],
            status_msg: "Connected to RustedColor daemon".into(),
            last_paint: None,
            hover_led: None,
            selected_effect_id: first_effect,
            add_effect_class: "RainbowWave".into(),
            selected_measure_id: first_measure,
            new_measure_name: "CPU Temp".into(),
            new_profile_name: "default".into(),
            autostart_cfg: crate::autostart::read_autostart_config(),
        }
    }

    /// Fetch a snapshot on the UI thread. Only used right after a request that has to be
    /// answered before the next frame; everything else comes from the worker.
    fn refresh_snapshot(&mut self) {
        // A snapshot the worker started fetching before this one is older: have it ignored.
        self.worker.bump_epoch();
        if let Ok(IpcResponse::Snapshot(s)) = self.client.call(&IpcRequest::GetSnapshot) {
            self.snap = *s;
            self.reapply_pending();
        }
    }

    fn reapply_pending(&mut self) {
        for (_, req) in &self.pending {
            apply_optimistic(&mut self.snap, req);
        }
    }

    /// Take the worker's newest snapshot and status line, if it has any.
    fn poll_worker(&mut self) {
        let (published, status) = self.worker.take();
        if let Some(status) = status {
            self.status_msg = status;
        }
        if let Some(published) = published
            && published.epoch >= self.worker.current_epoch()
            && let Some(snapshot) = published.snapshot
        {
            self.snap = snapshot;
            self.pending.retain(|(seq, _)| *seq > published.done_seq);
            self.reapply_pending();
        }
    }

    /// Queue a hardware request on the worker and show its effect straight away.
    fn send_async(&mut self, req: IpcRequest) {
        self.next_seq += 1;
        apply_optimistic(&mut self.snap, &req);
        self.pending.push((self.next_seq, req.clone()));
        self.worker.submit(self.next_seq, req);
    }

    /// Hardware requests go to the worker; the rest are quick and are answered in place.
    fn dispatch(&mut self, req: IpcRequest) {
        if touches_hardware(&req) {
            self.send_async(req);
        } else {
            let _ = self.send(req);
        }
    }

    fn send(&mut self, req: IpcRequest) -> Option<IpcResponse> {
        match self.client.call(&req) {
            Ok(resp) => {
                match &resp {
                    IpcResponse::Ok { message } => self.status_msg = message.clone(),
                    IpcResponse::Err(err) => self.status_msg = err.clone(),
                    _ => {}
                }
                self.refresh_snapshot();
                Some(resp)
            }
            Err(e) => {
                self.status_msg = format!("Daemon IPC error: {e}");
                None
            }
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, theme: AppTheme) {
        self.theme = theme;
        apply_theme(ctx, theme);
        let _ = self.send(IpcRequest::SetTheme {
            theme: theme.as_str().into(),
        });
    }

    fn rgb_to_egui(c: RgbColor) -> Color32 {
        Color32::from_rgb(c.r(), c.g(), c.b())
    }

    pub(crate) fn map_strip_x_to_led_idx(
        pointer_x: f32,
        strip_left: f32,
        strip_width: f32,
        led_count: usize,
    ) -> Option<usize> {
        if led_count == 0 || strip_width <= 0.0 {
            return None;
        }
        let rel = ((pointer_x - strip_left) / strip_width).clamp(0.0, 1.0);
        let idx = (rel * led_count as f32).floor() as usize;
        Some(idx.min(led_count - 1))
    }

    pub(crate) fn map_matrix_cell_to_led_idx(
        zone_start_idx: usize,
        matrix: &MatrixMap,
        row: usize,
        col: usize,
        total_leds: usize,
    ) -> Option<usize> {
        if matrix.height == 0 || matrix.width == 0 {
            return None;
        }
        if row >= matrix.height as usize || col >= matrix.width as usize {
            return None;
        }
        let cell = *matrix.map.get(row * matrix.width as usize + col)?;
        if cell == u32::MAX {
            return None;
        }
        let global = zone_start_idx.checked_add(cell as usize)?;
        (global < total_leds).then_some(global)
    }

    /// Draw `colors` as a strip. With more LEDs than pixels, one segment per pixel column is
    /// drawn (each showing the LED under its left edge) instead of thousands of slivers.
    fn draw_led_strip(ui: &mut egui::Ui, p: Palette, colors: &[RgbColor], height: f32) -> StripInteraction {
        let desired = Vec2::new(ui.available_width().max(140.0), height);
        let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click_and_drag());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(8), p.canvas);
        let inner = rect.shrink(3.0);
        let n = colors.len();
        if n > 0 {
            let segments = n.min((inner.width().floor() as usize).max(1));
            let gap = if segments <= 40 { 2.0 } else { 0.0 };
            let rounding = if segments <= 40 { CornerRadius::same(4) } else { CornerRadius::ZERO };
            let step = inner.width() / segments as f32;
            for seg_idx in 0..segments {
                let led = if segments == n { seg_idx } else { seg_idx * n / segments };
                let x0 = inner.left() + seg_idx as f32 * step + gap * 0.5;
                let x1 = (inner.left() + (seg_idx + 1) as f32 * step - gap * 0.5).max(x0 + 1.0);
                let seg = egui::Rect::from_min_max(
                    egui::pos2(x0, inner.top()),
                    egui::pos2(x1, inner.bottom()),
                );
                painter.rect_filled(seg, rounding, Self::rgb_to_egui(colors[led]));
            }
        }
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, p.border),
            egui::StrokeKind::Inside,
        );
        let led_at = |pos: egui::Pos2| Self::map_strip_x_to_led_idx(pos.x, inner.left(), inner.width(), n);
        let hovered = resp.hover_pos().and_then(led_at);
        let pressed = if resp.clicked() || resp.dragged() {
            resp.interact_pointer_pos().and_then(led_at)
        } else {
            None
        };
        // Mark the LED under the pointer, so it is clear which one a click will paint.
        if let Some(led) = pressed.or(hovered) {
            let step = inner.width() / n as f32;
            let x0 = inner.left() + led as f32 * step;
            let mark = egui::Rect::from_min_max(
                egui::pos2(x0, inner.top()),
                egui::pos2((x0 + step).max(x0 + 2.0), inner.bottom()),
            );
            painter.rect_stroke(mark, CornerRadius::same(2), Stroke::new(1.5_f32, p.text), egui::StrokeKind::Outside);
        }
        StripInteraction { hovered, pressed }
    }

    /// The LEDs a press on `led` should paint: every LED from the last one painted in this drag
    /// up to `led`, so a fast drag leaves no gaps, minus those that already have the colour.
    pub(crate) fn leds_to_paint(
        last_painted: Option<usize>,
        led: usize,
        colors: &[RgbColor],
        color: RgbColor,
    ) -> Vec<usize> {
        let from = last_painted.unwrap_or(led);
        (from.min(led)..=from.max(led))
            .filter(|&i| colors.get(i).is_some_and(|c| *c != color))
            .collect()
    }

    fn draw_led_matrix(
        ui: &mut egui::Ui,
        p: Palette,
        zone_start_idx: usize,
        matrix: &MatrixMap,
        all_colors: &[RgbColor],
    ) -> Option<usize> {
        if matrix.width == 0 || matrix.height == 0 {
            return None;
        }
        let cell_px = (ui.available_width() / matrix.width as f32).clamp(14.0, 28.0);
        let desired = Vec2::new(cell_px * matrix.width as f32, cell_px * matrix.height as f32);
        let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click_and_drag());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(6), p.canvas);
        for row in 0..matrix.height as usize {
            for col in 0..matrix.width as usize {
                if let Some(led_idx) = Self::map_matrix_cell_to_led_idx(
                    zone_start_idx,
                    matrix,
                    row,
                    col,
                    all_colors.len(),
                ) {
                    let x0 = rect.left() + col as f32 * cell_px + 1.5;
                    let y0 = rect.top() + row as f32 * cell_px + 1.5;
                    let cell_rect = egui::Rect::from_min_size(
                        egui::pos2(x0, y0),
                        Vec2::splat((cell_px - 3.0).max(4.0)),
                    );
                    painter.rect_filled(cell_rect, CornerRadius::same(3), Self::rgb_to_egui(all_colors[led_idx]));
                    painter.rect_stroke(
                        cell_rect,
                        CornerRadius::same(3),
                        Stroke::new(0.8_f32, p.border),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        if (resp.clicked() || resp.dragged())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let col = ((pos.x - rect.left()) / cell_px).floor() as isize;
            let row = ((pos.y - rect.top()) / cell_px).floor() as isize;
            if row >= 0 && col >= 0 {
                return Self::map_matrix_cell_to_led_idx(
                    zone_start_idx,
                    matrix,
                    row as usize,
                    col as usize,
                    all_colors.len(),
                );
            }
        }
        None
    }

    fn nav_button(&mut self, ui: &mut egui::Ui, p: Palette, tab: Tab, icon: &str, label: &str) {
        let active = self.active_tab == tab;
        let bg = if active {
            p.accent_bg.gamma_multiply(0.18)
        } else {
            Color32::TRANSPARENT
        };
        let fg = if active { p.accent } else { p.text };
        let stroke = if active {
            Stroke::new(1.0_f32, p.accent.gamma_multiply(0.45))
        } else {
            Stroke::NONE
        };

        let btn = egui::Button::new(
            RichText::new(format!("{}   {}", icon, label))
                .size(14.5)
                .strong()
                .color(fg),
        )
        .fill(bg)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(ui.available_width(), 38.0));

        if ui.add(btn).clicked() {
            self.active_tab = tab;
        }
    }

    fn ui_devices(&mut self, ui: &mut egui::Ui, p: Palette) {
        // Lend the controllers to the frame instead of cloning them: a clone copies a name per
        // LED for every device, every frame, which is what made large devices slow to draw.
        let controllers = std::mem::take(&mut self.snap.controllers);
        let pending_req = self.ui_devices_inner(ui, p, &controllers);
        // Unless a request answered in place has just fetched newer ones, give them back.
        if self.snap.controllers.is_empty() {
            self.snap.controllers = controllers;
        }
        if let Some(req) = pending_req {
            self.dispatch(req);
        }
    }

    fn ui_devices_inner(
        &mut self,
        ui: &mut egui::Ui,
        p: Palette,
        controllers: &[ControllerState],
    ) -> Option<IpcRequest> {
        let mut pending_req: Option<IpcRequest> = None;

        egui::SidePanel::left("devices_list")
            .resizable(true)
            .default_width(270.0)
            .frame(egui::Frame::NONE.fill(p.canvas).inner_margin(Margin::symmetric(8, 8)))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Detected Hardware").size(16.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_btn(ui, p, icons::REFRESH, "Rescan").clicked() {
                            pending_req = Some(IpcRequest::RescanDevices);
                        }
                    });
                });
                ui.add_space(6.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    if controllers.is_empty() {
                        card_frame(p).show(ui, |ui| {
                            ui.label(RichText::new("No RGB devices detected.").color(p.text_muted));
                            ui.add_space(6.0);
                            if primary_btn(ui, p, icons::PLUS, "Add Virtual Strip").clicked() {
                                pending_req = Some(IpcRequest::AddVirtualStrip);
                            }
                        });
                    } else {
                        for (idx, st) in controllers.iter().enumerate() {
                            let selected = self.selected_device == idx;
                            let dev_icon = icons::device_icon(st.device_type);
                            let frame = egui::Frame::NONE
                                .fill(if selected { p.accent_bg.gamma_multiply(0.16) } else { p.card })
                                .stroke(Stroke::new(
                                    if selected { 1.5_f32 } else { 1.0_f32 },
                                    if selected { p.accent } else { p.border },
                                ))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(12));

                            let resp = frame
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(dev_icon)
                                                .size(26.0)
                                                .color(if selected { p.accent } else { p.text_muted }),
                                        );
                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&st.name).size(14.0).strong());
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} • {} LEDs",
                                                    st.device_type,
                                                    st.colors.len()
                                                ))
                                                .size(12.0)
                                                .color(p.text_muted),
                                            );
                                        });
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());

                            if resp.clicked() {
                                self.selected_device = idx;
                                self.selected_zone = None;
                            }
                            ui.add_space(6.0);
                        }
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.canvas).inner_margin(Margin::same(12)))
            .show_inside(ui, |ui| {
                let Some(snapshot) = controllers.get(self.selected_device) else {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Select a device to configure").size(16.0).color(p.text_muted));
                    });
                    return;
                };

                let dev_idx = self.selected_device;
                let dev_icon = icons::device_icon(snapshot.device_type);
                let col = RgbColor::from_rgb(self.picker_rgb[0], self.picker_rgb[1], self.picker_rgb[2]);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    // 1. Device Hero Card (click/drag to paint single LEDs)
                    card_frame(p).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(dev_icon).size(34.0).color(p.accent));
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&snapshot.name).size(20.0).strong());
                                ui.horizontal_wrapped(|ui| {
                                    pill_badge(ui, p.pill_bg, p.text, &snapshot.vendor);
                                    pill_badge(ui, p.pill_bg, p.text_muted, &snapshot.device_type.to_string());
                                    if !snapshot.version.is_empty() {
                                        pill_badge(ui, p.pill_bg, p.text_muted, &format!("FW {}", snapshot.version));
                                    }
                                    pill_badge(ui, p.pill_bg, p.accent, &format!("{} LEDs", snapshot.colors.len()));
                                });
                            });
                        });
                        ui.add_space(10.0);
                        let hint = match self.hover_led {
                            Some(led) => {
                                let zone = snapshot
                                    .zones
                                    .iter()
                                    .find(|z| led >= z.start_idx && led < z.start_idx + z.leds_count as usize)
                                    .map(|z| format!(" • {}", z.name))
                                    .unwrap_or_default();
                                format!("LED {} of {}{} — click or drag to paint", led + 1, snapshot.colors.len(), zone)
                            }
                            None => "Click or drag on LEDs to paint them:".to_string(),
                        };
                        ui.label(RichText::new(hint).size(12.0).color(p.text_muted));
                        let strip = Self::draw_led_strip(ui, p, &snapshot.colors, 28.0);
                        self.hover_led = strip.hovered;
                        match strip.pressed {
                            Some(led) => {
                                let last = self.last_paint.filter(|(d, _)| *d == dev_idx).map(|(_, l)| l);
                                let leds = Self::leds_to_paint(last, led, &snapshot.colors, col);
                                if !leds.is_empty() {
                                    pending_req = Some(IpcRequest::SetLeds { device: dev_idx, leds, color: col });
                                }
                                self.last_paint = Some((dev_idx, led));
                            }
                            None => self.last_paint = None,
                        }
                        if let Some(z_idx) = self.selected_zone
                            && let Some(zone) = snapshot.zones.get(z_idx)
                            && let Some(ref mm) = zone.matrix_map
                        {
                            ui.add_space(8.0);
                            if let Some(led_idx) = Self::draw_led_matrix(ui, p, zone.start_idx, mm, &snapshot.colors)
                                && snapshot.colors.get(led_idx) != Some(&col)
                            {
                                pending_req = Some(IpcRequest::SetLeds {
                                    device: dev_idx,
                                    leds: vec![led_idx],
                                    color: col,
                                });
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // 2. Color & Quick Actions Card
                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Color Control", icons::PALETTE)).size(15.0).strong());
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.color_edit_button_srgb(&mut self.picker_rgb);
                            ui.add_space(6.0);
                            for &(name, rgb) in PRESET_SWATCHES {
                                let swatch_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                                let selected = self.picker_rgb == rgb;
                                let btn = egui::Button::new("")
                                    .fill(swatch_col)
                                    .stroke(Stroke::new(
                                        if selected { 2.5_f32 } else { 1.0_f32 },
                                        if selected { p.accent } else { p.border },
                                    ))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(26.0, 26.0));
                                if ui.add(btn).on_hover_text(name).clicked() {
                                    self.picker_rgb = rgb;
                                }
                            }
                        });
                        ui.add_space(10.0);
                        let col = RgbColor::from_rgb(self.picker_rgb[0], self.picker_rgb[1], self.picker_rgb[2]);
                        ui.horizontal_wrapped(|ui| {
                            if primary_btn(ui, p, icons::PALETTE, "Apply to All LEDs").clicked() {
                                pending_req = Some(IpcRequest::SetAllLeds { device: dev_idx, color: col });
                            }
                            if let Some(z_idx) = self.selected_zone
                                && secondary_btn(ui, p, icons::LED_STRIP, "Apply to Selected Zone").clicked()
                            {
                                pending_req = Some(IpcRequest::SetZoneLeds {
                                    device: dev_idx,
                                    zone: z_idx,
                                    color: col,
                                });
                            }
                            if secondary_btn(ui, p, icons::FLASH, "Direct Mode").clicked() {
                                pending_req = Some(IpcRequest::SetCustomMode { device: dev_idx });
                            }
                            if secondary_btn(ui, p, icons::SAVE, "Save to Flash").clicked() {
                                pending_req = Some(IpcRequest::SaveMode { device: dev_idx });
                            }
                            if danger_btn(ui, p, icons::POWER, "All Off").clicked() {
                                pending_req = Some(IpcRequest::SetAllLeds {
                                    device: dev_idx,
                                    color: RgbColor::BLACK,
                                });
                            }
                        });
                    });

                    ui.add_space(10.0);

                    // 3. Hardware Mode Card
                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Hardware Mode", icons::TUNE)).size(15.0).strong());
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Active Mode:");
                            let mut active = snapshot.active_mode;
                            let active_name = snapshot
                                .modes
                                .get(active)
                                .map(|m| m.name.as_str())
                                .unwrap_or("None");
                            egui::ComboBox::from_id_salt("mode_combo")
                                .selected_text(active_name)
                                .width(200.0)
                                .show_ui(ui, |ui| {
                                    for (m_idx, m) in snapshot.modes.iter().enumerate() {
                                        if ui.selectable_value(&mut active, m_idx, &m.name).changed() {
                                            pending_req = Some(IpcRequest::SetMode {
                                                device: dev_idx,
                                                mode_idx: active,
                                                brightness: None,
                                                speed: None,
                                            });
                                        }
                                    }
                                });
                        });
                        if let Some(mode) = snapshot.modes.get(snapshot.active_mode) {
                            if mode.flags.contains(ModeFlags::HAS_BRIGHTNESS) {
                                let mut br = mode.brightness;
                                let min = mode.brightness_min.min(mode.brightness_max);
                                let max = mode.brightness_min.max(mode.brightness_max);
                                if ui.add(egui::Slider::new(&mut br, min..=max).text("Brightness")).changed() {
                                    pending_req = Some(IpcRequest::SetMode {
                                        device: dev_idx,
                                        mode_idx: snapshot.active_mode,
                                        brightness: Some(br),
                                        speed: None,
                                    });
                                }
                            }
                            if mode.flags.contains(ModeFlags::HAS_SPEED) {
                                let mut sp = mode.speed;
                                let min = mode.speed_min.min(mode.speed_max);
                                let max = mode.speed_min.max(mode.speed_max);
                                if ui.add(egui::Slider::new(&mut sp, min..=max).text("Speed")).changed() {
                                    pending_req = Some(IpcRequest::SetMode {
                                        device: dev_idx,
                                        mode_idx: snapshot.active_mode,
                                        brightness: None,
                                        speed: Some(sp),
                                    });
                                }
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // 4. Zones Card
                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Zones & LED Counts", icons::LED_STRIP)).size(15.0).strong());
                        ui.add_space(6.0);
                        for (z_idx, zone) in snapshot.zones.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let selected = self.selected_zone == Some(z_idx);
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(format!("{}  ({})", zone.name, zone.leds_count)).size(13.5),
                                    )
                                    .clicked()
                                {
                                    self.selected_zone = Some(z_idx);
                                }
                                if zone.is_resizable() {
                                    let mut sz = zone.leds_count;
                                    if ui
                                        .add(egui::Slider::new(&mut sz, zone.leds_min..=zone.leds_max).text("LEDs"))
                                        .changed()
                                    {
                                        pending_req = Some(IpcRequest::ResizeZone {
                                            device: dev_idx,
                                            zone: z_idx,
                                            size: sz,
                                        });
                                    }
                                }
                            });
                        }
                    });
                });
            });

        pending_req
    }

    fn ui_effects(&mut self, ui: &mut egui::Ui, p: Palette) {
        // Lend the controllers to the frame instead of cloning them: a clone copies a name per
        // LED for every device, every frame, which is what made large devices slow to draw.
        let controllers = std::mem::take(&mut self.snap.controllers);
        let pending_req = self.ui_effects_inner(ui, p, &controllers);
        // Unless a request answered in place has just fetched newer ones, give them back.
        if self.snap.controllers.is_empty() {
            self.snap.controllers = controllers;
        }
        if let Some(req) = pending_req {
            self.dispatch(req);
        }
    }

    fn ui_effects_inner(
        &mut self,
        ui: &mut egui::Ui,
        p: Palette,
        controllers: &[ControllerState],
    ) -> Option<IpcRequest> {
        let mut pending_req: Option<IpcRequest> = None;

        egui::SidePanel::left("effects_list")
            .resizable(true)
            .default_width(275.0)
            .frame(egui::Frame::NONE.fill(p.canvas).inner_margin(Margin::same(8)))
            .show_inside(ui, |ui| {
                ui.label(RichText::new(format!("{}  Effects Studio", icons::AUTO_FIX)).size(16.0).strong());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("add_effect_combo")
                        .selected_text(&self.add_effect_class)
                        .width(165.0)
                        .show_ui(ui, |ui| {
                            for desc in available_effects() {
                                ui.selectable_value(
                                    &mut self.add_effect_class,
                                    desc.class_name.to_string(),
                                    format!("[{}] {}", desc.category.label(), desc.display_name),
                                );
                            }
                        });
                    if primary_btn(ui, p, icons::PLUS, "Add").clicked()
                        && let Some(IpcResponse::Id { id }) = self.send(IpcRequest::AddEffect {
                            class_name: self.add_effect_class.clone(),
                        })
                    {
                        self.selected_effect_id = Some(id);
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if danger_btn(ui, p, icons::STOP, "Stop All").clicked() {
                        pending_req = Some(IpcRequest::StopAllEffects);
                    }
                    if secondary_btn(ui, p, icons::SAVE, "Save").clicked() {
                        pending_req = Some(IpcRequest::SaveEffects);
                    }
                });
                ui.add_space(8.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for e in &self.snap.effects {
                        let sel = self.selected_effect_id == Some(e.id);
                        let frame = egui::Frame::NONE
                            .fill(if sel { p.accent_bg.gamma_multiply(0.16) } else { p.card })
                            .stroke(Stroke::new(
                                if sel { 1.5_f32 } else { 1.0_f32 },
                                if sel { p.accent } else { p.border },
                            ))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10));
                        let resp = frame
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let dot = if e.running { icons::PLAY } else { icons::STOP };
                                    ui.label(RichText::new(dot).size(16.0).color(if e.running { p.success } else { p.text_muted }));
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&e.custom_name).size(13.5).strong());
                                        ui.label(RichText::new(&e.class_name).size(11.5).color(p.text_muted));
                                    });
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            self.selected_effect_id = Some(e.id);
                        }
                        ui.add_space(5.0);
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.canvas).inner_margin(Margin::same(12)))
            .show_inside(ui, |ui| {
                let Some(sel_id) = self.selected_effect_id else {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Select or add an effect").size(15.0).color(p.text_muted));
                    });
                    return;
                };
                let Some(mut inst) = self.snap.effects.iter().find(|e| e.id == sel_id).cloned() else {
                    return;
                };
                let mut changed = false;

                egui::ScrollArea::vertical().show(ui, |ui| {
                    card_frame(p).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.text_edit_singleline(&mut inst.custom_name).changed() {
                                changed = true;
                            }
                            pill_badge(ui, p.pill_bg, p.accent, &inst.class_name);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if danger_btn(ui, p, icons::DELETE, "Delete").clicked() {
                                    pending_req = Some(IpcRequest::RemoveEffect { id: sel_id });
                                    self.selected_effect_id = None;
                                }
                                if inst.running {
                                    if danger_btn(ui, p, icons::STOP, "Stop").clicked() {
                                        pending_req = Some(IpcRequest::SetEffectRunning { id: sel_id, running: false });
                                    }
                                } else if success_btn(ui, p, icons::PLAY, "Start").clicked() {
                                    pending_req = Some(IpcRequest::SetEffectRunning { id: sel_id, running: true });
                                }
                            });
                        });
                        ui.add_space(8.0);
                        Self::draw_led_strip(ui, p, &inst.preview, 32.0);
                    });

                    ui.add_space(10.0);

                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Parameters", icons::TUNE)).size(15.0).strong());
                        ui.add_space(6.0);
                        changed |= ui.add(egui::Slider::new(&mut inst.params.fps, 1..=120).text("FPS")).changed();
                        changed |= ui.add(egui::Slider::new(&mut inst.params.speed, 1..=200).text("Speed")).changed();
                        if let Some(ref lbl) = inst.slider2_label {
                            changed |= ui.add(egui::Slider::new(&mut inst.params.slider2_val, 1..=100).text(lbl)).changed();
                        }
                        changed |= ui.add(egui::Slider::new(&mut inst.params.brightness, 0..=100).text("Brightness %")).changed();
                        changed |= ui.add(egui::Slider::new(&mut inst.params.temperature, -100..=100).text("Temperature")).changed();
                        ui.horizontal(|ui| {
                            changed |= ui.checkbox(&mut inst.params.random_colors, "Random Colors").changed();
                            changed |= ui.checkbox(&mut inst.params.auto_start, "Auto Start").changed();
                        });
                        if inst.class_name == "GifPlayer" {
                            ui.horizontal(|ui| {
                                ui.label("GIF File:");
                                let mut path_str = inst
                                    .params
                                    .gif_path
                                    .as_ref()
                                    .map(|p| p.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                if ui.text_edit_singleline(&mut path_str).changed() {
                                    inst.params.gif_path = if path_str.trim().is_empty() {
                                        None
                                    } else {
                                        Some(std::path::PathBuf::from(path_str.trim()))
                                    };
                                    changed = true;
                                }
                            });
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Palette:");
                            for c in &mut inst.params.user_colors {
                                let mut rgb = [c.r(), c.g(), c.b()];
                                if ui.color_edit_button_srgb(&mut rgb).changed() {
                                    *c = RgbColor::from_rgb(rgb[0], rgb[1], rgb[2]);
                                    changed = true;
                                }
                            }
                            if secondary_btn(ui, p, icons::PLUS, "").clicked() {
                                inst.params.user_colors.push(RgbColor::WHITE);
                                changed = true;
                            }
                            if inst.params.user_colors.len() > 1 && secondary_btn(ui, p, icons::DELETE, "").clicked() {
                                inst.params.user_colors.pop();
                                changed = true;
                            }
                        });
                    });

                    ui.add_space(10.0);

                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Target Zones", icons::DEVICES)).size(15.0).strong());
                        changed |= ui.checkbox(&mut inst.select_all, "Apply to All Controller Zones").changed();
                        if !inst.select_all {
                            for st in controllers {
                                let icon = icons::device_icon(st.device_type);
                                for (z_idx, zone) in st.zones.iter().enumerate() {
                                    let existing = inst
                                        .targets
                                        .iter()
                                        .position(|t| t.controller_name == st.name && t.zone_idx == z_idx);
                                    let mut checked = existing.is_some();
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut checked, format!("{} {} :: {}", icon, st.name, zone.name)).changed() {
                                            if checked {
                                                inst.targets.push(ZoneTarget {
                                                    controller_name: st.name.clone(),
                                                    zone_idx: z_idx,
                                                    reverse: false,
                                                });
                                            } else if let Some(pos) = existing {
                                                inst.targets.remove(pos);
                                            }
                                            changed = true;
                                        }
                                        if let Some(pos) = existing {
                                            changed |= ui.checkbox(&mut inst.targets[pos].reverse, "Reverse").changed();
                                        }
                                    });
                                }
                            }
                        }
                    });
                });

                if changed && pending_req.is_none() {
                    pending_req = Some(IpcRequest::UpdateEffect {
                        id: inst.id,
                        custom_name: inst.custom_name,
                        select_all: inst.select_all,
                        params: inst.params,
                        targets: inst.targets,
                    });
                }
            });

        pending_req
    }

    fn ui_hardware_sync(&mut self, ui: &mut egui::Ui, p: Palette) {
        // Lend the controllers to the frame instead of cloning them: a clone copies a name per
        // LED for every device, every frame, which is what made large devices slow to draw.
        let controllers = std::mem::take(&mut self.snap.controllers);
        let pending_req = self.ui_hardware_sync_inner(ui, p, &controllers);
        // Unless a request answered in place has just fetched newer ones, give them back.
        if self.snap.controllers.is_empty() {
            self.snap.controllers = controllers;
        }
        if let Some(req) = pending_req {
            self.dispatch(req);
        }
    }

    fn ui_hardware_sync_inner(
        &mut self,
        ui: &mut egui::Ui,
        p: Palette,
        controllers: &[ControllerState],
    ) -> Option<IpcRequest> {
        let mut pending_req: Option<IpcRequest> = None;
        let hw_devices = self.snap.hw_devices.clone();

        egui::SidePanel::left("hwsync_list")
            .resizable(true)
            .default_width(265.0)
            .frame(egui::Frame::NONE.fill(p.canvas).inner_margin(Margin::same(8)))
            .show_inside(ui, |ui| {
                ui.label(RichText::new(format!("{}  Hardware Sync", icons::THERMOMETER)).size(16.0).strong());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_measure_name).desired_width(145.0));
                    if primary_btn(ui, p, icons::PLUS, "Add").clicked()
                        && let Some(IpcResponse::Id { id }) = self.send(IpcRequest::AddMeasure {
                            name: self.new_measure_name.clone(),
                        })
                    {
                        self.selected_measure_id = Some(id);
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if danger_btn(ui, p, icons::STOP, "Stop All").clicked() {
                        pending_req = Some(IpcRequest::StopAllMeasures);
                    }
                    if secondary_btn(ui, p, icons::SAVE, "Save").clicked() {
                        pending_req = Some(IpcRequest::SaveMeasures);
                    }
                });
                ui.add_space(8.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for m in &self.snap.measures {
                        let sel = self.selected_measure_id == Some(m.id);
                        let frame = egui::Frame::NONE
                            .fill(if sel { p.accent_bg.gamma_multiply(0.16) } else { p.card })
                            .stroke(Stroke::new(
                                if sel { 1.5_f32 } else { 1.0_f32 },
                                if sel { p.accent } else { p.border },
                            ))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10));
                        let resp = frame
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let dot = if m.running { icons::PLAY } else { icons::STOP };
                                    ui.label(RichText::new(dot).size(15.0).color(if m.running { p.success } else { p.text_muted }));
                                    ui.label(RichText::new(&m.name).size(13.5).strong());
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        pill_badge(ui, p.pill_bg, Self::rgb_to_egui(m.current_color), &format!("{:.1}", m.current_value));
                                    });
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            self.selected_measure_id = Some(m.id);
                        }
                        ui.add_space(5.0);
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.canvas).inner_margin(Margin::same(12)))
            .show_inside(ui, |ui| {
                let Some(sel_id) = self.selected_measure_id else {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Select or add a hardware telemetry measure").size(15.0).color(p.text_muted));
                    });
                    return;
                };
                let Some(mut m) = self.snap.measures.iter().find(|m| m.id == sel_id).cloned() else {
                    return;
                };
                let mut changed = false;

                let unit = hw_devices
                    .get(m.hardware_idx)
                    .and_then(|d| d.features.get(m.feature_idx))
                    .map(|f| f.unit.as_str())
                    .unwrap_or("");

                egui::ScrollArea::vertical().show(ui, |ui| {
                    card_frame(p).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            changed |= ui.text_edit_singleline(&mut m.name).changed();
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if danger_btn(ui, p, icons::DELETE, "Delete").clicked() {
                                    pending_req = Some(IpcRequest::RemoveMeasure { id: sel_id });
                                    self.selected_measure_id = None;
                                }
                                if m.running {
                                    if danger_btn(ui, p, icons::STOP, "Stop").clicked() {
                                        pending_req = Some(IpcRequest::SetMeasureRunning { id: sel_id, running: false });
                                    }
                                } else if success_btn(ui, p, icons::PLAY, "Start").clicked() {
                                    pending_req = Some(IpcRequest::SetMeasureRunning { id: sel_id, running: true });
                                }
                            });
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{:.1} {}", m.current_value, unit)).size(26.0).strong().color(p.accent));
                            ui.label(RichText::new(format!("(smoothed {:.1} {})", m.smoothed_value, unit)).size(13.0).color(p.text_muted));
                        });
                        ui.add_space(6.0);
                        Self::draw_led_strip(ui, p, &vec![m.current_color; 20], 22.0);
                    });

                    ui.add_space(10.0);

                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Sensor Source", icons::SINE_WAVE)).size(15.0).strong());
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Hardware:");
                            let hw_name = hw_devices.get(m.hardware_idx).map(|d| d.name.as_str()).unwrap_or("None");
                            egui::ComboBox::from_id_salt("hw_dev_combo")
                                .selected_text(hw_name)
                                .show_ui(ui, |ui| {
                                    for (i, d) in hw_devices.iter().enumerate() {
                                        if ui.selectable_value(&mut m.hardware_idx, i, &d.name).changed() {
                                            m.feature_idx = 0;
                                            changed = true;
                                        }
                                    }
                                });
                            ui.label("Sensor:");
                            let feat_name = hw_devices
                                .get(m.hardware_idx)
                                .and_then(|d| d.features.get(m.feature_idx))
                                .map(|f| f.name.as_str())
                                .unwrap_or("None");
                            egui::ComboBox::from_id_salt("hw_feat_combo")
                                .selected_text(feat_name)
                                .show_ui(ui, |ui| {
                                    if let Some(dev) = hw_devices.get(m.hardware_idx) {
                                        for (fi, f) in dev.features.iter().enumerate() {
                                            changed |= ui.selectable_value(&mut m.feature_idx, fi, &f.name).changed();
                                        }
                                    }
                                });
                        });
                        changed |= ui.add(egui::Slider::new(&mut m.refresh_interval_ms, 50..=5000).text("Poll Interval (ms)")).changed();
                        changed |= ui.add(egui::Slider::new(&mut m.fps, 1..=60).text("FPS")).changed();
                        changed |= ui.add(egui::Slider::new(&mut m.brightness, 0..=100).text("Brightness %")).changed();
                        changed |= ui.checkbox(&mut m.auto_start, "Auto Start").changed();
                    });

                    ui.add_space(10.0);

                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Color Gradient Stops", icons::PALETTE)).size(15.0).strong());
                        ui.add_space(6.0);
                        let min_v = m.measure_color.min_value();
                        let max_v = m.measure_color.max_value();
                        let grad_preview: Vec<RgbColor> = (0..32)
                            .map(|i| m.measure_color.sample(min_v + (max_v - min_v) * (i as f64 / 31.0)))
                            .collect();
                        Self::draw_led_strip(ui, p, &grad_preview, 20.0);
                        ui.add_space(6.0);

                        let stops_len = m.measure_color.stops.len();
                        let mut remove_stop = None;
                        for (si, stop) in m.measure_color.stops.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                changed |= ui.add(egui::DragValue::new(&mut stop.value).speed(0.5).prefix("Val: ")).changed();
                                let mut rgb = [stop.color.r(), stop.color.g(), stop.color.b()];
                                if ui.color_edit_button_srgb(&mut rgb).changed() {
                                    stop.color = RgbColor::from_rgb(rgb[0], rgb[1], rgb[2]);
                                    changed = true;
                                }
                                if stops_len > 2 && secondary_btn(ui, p, icons::DELETE, "").clicked() {
                                    remove_stop = Some(si);
                                }
                            });
                        }
                        if let Some(si) = remove_stop {
                            m.measure_color.stops.remove(si);
                            changed = true;
                        }
                        if secondary_btn(ui, p, icons::PLUS, "Add Color Stop").clicked() {
                            let next_val = m.measure_color.max_value() + 10.0;
                            m.measure_color.stops.push(ColorStop {
                                value: if next_val.is_finite() { next_val } else { 100.0 },
                                color: RgbColor::RED,
                            });
                            changed = true;
                        }
                    });

                    ui.add_space(10.0);

                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  Target Zones", icons::DEVICES)).size(15.0).strong());
                        changed |= ui.checkbox(&mut m.select_all, "Apply to All Controller Zones").changed();
                        if !m.select_all {
                            for st in controllers {
                                let icon = icons::device_icon(st.device_type);
                                for (z_idx, zone) in st.zones.iter().enumerate() {
                                    let existing = m
                                        .targets
                                        .iter()
                                        .position(|t| t.controller_name == st.name && t.zone_idx == z_idx);
                                    let mut checked = existing.is_some();
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut checked, format!("{} {} :: {}", icon, st.name, zone.name)).changed() {
                                            if checked {
                                                m.targets.push(SyncZoneTarget {
                                                    controller_name: st.name.clone(),
                                                    zone_idx: z_idx,
                                                    is_percentage_fill: false,
                                                    brightness: 100,
                                                    reverse: false,
                                                });
                                            } else if let Some(pos) = existing {
                                                m.targets.remove(pos);
                                            }
                                            changed = true;
                                        }
                                        if let Some(pos) = existing {
                                            changed |= ui.checkbox(&mut m.targets[pos].is_percentage_fill, "% Fill").changed();
                                            changed |= ui.checkbox(&mut m.targets[pos].reverse, "Reverse").changed();
                                        }
                                    });
                                }
                            }
                        }
                    });
                });

                if changed && pending_req.is_none() {
                    pending_req = Some(IpcRequest::UpdateMeasure {
                        id: m.id,
                        name: m.name,
                        hardware_idx: m.hardware_idx,
                        feature_idx: m.feature_idx,
                        refresh_interval_ms: m.refresh_interval_ms,
                        fps: m.fps,
                        brightness: m.brightness,
                        auto_start: m.auto_start,
                        select_all: m.select_all,
                        measure_color: m.measure_color,
                        targets: m.targets,
                    });
                }
            });

        pending_req
    }

    fn ui_profiles(&mut self, ui: &mut egui::Ui, p: Palette) {
        let mut pending_req: Option<IpcRequest> = None;
        let profiles = self.snap.profiles.clone();
        let startup = self.snap.startup_profile.clone();

        egui::ScrollArea::vertical().show(ui, |ui| {
            card_frame(p).show(ui, |ui| {
                ui.label(RichText::new(format!("{}  Save Current Profile", icons::FOLDER_STAR)).size(16.0).strong());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.new_profile_name);
                    if primary_btn(ui, p, icons::SAVE, "Save Profile").clicked() {
                        pending_req = Some(IpcRequest::SaveProfile {
                            name: self.new_profile_name.clone(),
                        });
                    }
                });
            });

            ui.add_space(10.0);

            card_frame(p).show(ui, |ui| {
                ui.label(RichText::new("Startup Profile").size(16.0).strong());
                ui.add_space(4.0);
                let mut selected = startup.clone().unwrap_or_default();
                let label = if selected.is_empty() { "(None)" } else { selected.as_str() };
                egui::ComboBox::from_id_salt("startup_profile_combo")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        if ui.selectable_value(&mut selected, String::new(), "(None)").changed() {
                            pending_req = Some(IpcRequest::SetStartupProfile { name: None });
                        }
                        for prof in &profiles {
                            if ui.selectable_value(&mut selected, prof.clone(), prof).changed() {
                                pending_req = Some(IpcRequest::SetStartupProfile { name: Some(prof.clone()) });
                            }
                        }
                    });
            });

            ui.add_space(10.0);

            card_frame(p).show(ui, |ui| {
                ui.label(RichText::new("Saved Profiles").size(16.0).strong());
                ui.add_space(6.0);
                if profiles.is_empty() {
                    ui.label(RichText::new("No saved profiles yet.").color(p.text_muted));
                } else {
                    for name in &profiles {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{}  {}", icons::FOLDER_STAR, name)).size(14.5).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if danger_btn(ui, p, icons::DELETE, "Delete").clicked() {
                                    pending_req = Some(IpcRequest::DeleteProfile { name: name.clone() });
                                }
                                if success_btn(ui, p, icons::PLAY, "Load").clicked() {
                                    pending_req = Some(IpcRequest::LoadProfile { name: name.clone() });
                                }
                            });
                        });
                        ui.separator();
                    }
                }
            });
        });

        if let Some(req) = pending_req {
            self.dispatch(req);
        }
    }

    fn ui_sdk_server(&mut self, ui: &mut egui::Ui, p: Palette) {
        let mut pending_req: Option<IpcRequest> = None;

        card_frame(p).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icons::SERVER_NETWORK).size(28.0).color(p.accent));
                ui.vertical(|ui| {
                    ui.label(RichText::new("OpenRGB Network SDK Server").size(18.0).strong());
                    ui.label(
                        RichText::new(format!(
                            "Endpoint {}:{} • Protocol v{}",
                            self.snap.sdk_host,
                            self.snap.sdk_port,
                            rustedcolor_sdk::OPENRGB_SDK_PROTOCOL_VERSION
                        ))
                        .color(p.text_muted),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.snap.sdk_running {
                        if danger_btn(ui, p, icons::STOP, "Stop Server").clicked() {
                            pending_req = Some(IpcRequest::StopSdk);
                        }
                        pill_badge(ui, p.success_bg.gamma_multiply(0.25), p.success, "RUNNING");
                    } else {
                        if success_btn(ui, p, icons::PLAY, "Start Server").clicked() {
                            pending_req = Some(IpcRequest::StartSdk);
                        }
                        pill_badge(ui, p.pill_bg, p.text_muted, "STOPPED");
                    }
                });
            });
        });

        ui.add_space(10.0);

        card_frame(p).show(ui, |ui| {
            ui.label(RichText::new("Connected SDK Clients").size(15.0).strong());
            ui.add_space(6.0);
            if self.snap.sdk_clients.is_empty() {
                ui.label(RichText::new("No external SDK clients connected.").color(p.text_muted));
            } else {
                for c in &self.snap.sdk_clients {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&c.name).strong());
                        pill_badge(ui, p.pill_bg, p.text_muted, &c.addr);
                        pill_badge(ui, p.pill_bg, p.accent, &format!("v{}", c.protocol_version));
                    });
                }
            }
        });

        if let Some(req) = pending_req {
            self.dispatch(req);
        }
    }

    fn ui_settings(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: Palette) {
        let mut pending_req: Option<IpcRequest> = None;
        let profiles = self.snap.profiles.clone();
        let mut minimize_to_tray = self.snap.minimize_to_tray;

        egui::ScrollArea::vertical().show(ui, |ui| {
            card_frame(p).show(ui, |ui| {
                ui.label(RichText::new(format!("{}  Appearance", icons::PALETTE)).size(16.0).strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let dark_active = self.theme == AppTheme::GitHubDark;
                    let light_active = self.theme == AppTheme::Light;
                    if (if dark_active {
                        primary_btn(ui, p, icons::MOON, "GitHub Dark (Active)")
                    } else {
                        secondary_btn(ui, p, icons::MOON, "GitHub Dark")
                    })
                    .clicked()
                    {
                        self.set_theme(ctx, AppTheme::GitHubDark);
                    }
                    if (if light_active {
                        primary_btn(ui, p, icons::SUN, "Clean Light (Active)")
                    } else {
                        secondary_btn(ui, p, icons::SUN, "Clean Light")
                    })
                    .clicked()
                    {
                        self.set_theme(ctx, AppTheme::Light);
                    }
                });
            });

            ui.add_space(10.0);

            card_frame(p).show(ui, |ui| {
                let active_on_disk = crate::autostart::is_autostart_enabled();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{}  Autostart & Tray Options", icons::COG))
                            .size(16.0)
                            .strong(),
                    );
                    if active_on_disk {
                        pill_badge(ui, p.success_bg.gamma_multiply(0.25), p.success, "ENABLED");
                    } else {
                        pill_badge(ui, p.pill_bg, p.text_muted, "DISABLED");
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "Desktop entry: {}",
                        crate::autostart::autostart_desktop_path().display()
                    ))
                    .size(12.0)
                    .color(p.text_muted),
                );
                ui.add_space(6.0);

                ui.checkbox(&mut self.autostart_cfg.enabled, "Launch automatically on login (XDG Autostart)");
                if ui
                    .checkbox(&mut minimize_to_tray, "Close / minimize to system tray (native Wayland daemon)")
                    .changed()
                {
                    pending_req = Some(IpcRequest::SetMinimizeToTray { enabled: minimize_to_tray });
                }

                ui.add_enabled_ui(self.autostart_cfg.enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.autostart_cfg.start_minimized, "Start Minimized");
                        ui.checkbox(&mut self.autostart_cfg.start_server, "Start SDK Server");
                        if self.autostart_cfg.start_server {
                            ui.add(
                                egui::DragValue::new(&mut self.autostart_cfg.server_port)
                                    .range(1024..=65535)
                                    .prefix("Port: "),
                            );
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Load Profile:");
                        let sel_text = if self.autostart_cfg.profile.is_empty() {
                            "(None)"
                        } else {
                            self.autostart_cfg.profile.as_str()
                        };
                        egui::ComboBox::from_id_salt("autostart_profile_combo")
                            .selected_text(sel_text)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.autostart_cfg.profile, String::new(), "(None)");
                                for prof in &profiles {
                                    ui.selectable_value(&mut self.autostart_cfg.profile, prof.clone(), prof);
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Extra Args:");
                        ui.text_edit_singleline(&mut self.autostart_cfg.extra_args);
                    });
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Command: {}", self.autostart_cfg.preview_exec()))
                        .size(11.5)
                        .monospace()
                        .color(p.text_muted),
                );
                if let Some(ref cur) = self.autostart_cfg.current_exec {
                    ui.label(
                        RichText::new(format!("Active on disk: {}", cur))
                            .size(11.5)
                            .monospace()
                            .color(p.accent),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary_btn(ui, p, icons::SAVE, "Apply Autostart").clicked() {
                        match crate::autostart::apply_autostart_config(&self.autostart_cfg) {
                            Ok(Some(path)) => {
                                self.autostart_cfg = crate::autostart::read_autostart_config();
                                self.status_msg = format!("Autostart saved: {}", path.display());
                            }
                            Ok(None) => {
                                self.autostart_cfg = crate::autostart::read_autostart_config();
                                self.status_msg = "Autostart disabled".into();
                            }
                            Err(e) => self.status_msg = format!("Autostart error: {e}"),
                        }
                    }
                    if secondary_btn(ui, p, icons::REFRESH, "Check Status").clicked() {
                        self.autostart_cfg = crate::autostart::read_autostart_config();
                        self.status_msg = if self.autostart_cfg.enabled {
                            "Autostart is enabled".into()
                        } else {
                            "Autostart is disabled".into()
                        };
                    }
                });
            });

            ui.add_space(10.0);

            card_frame(p).show(ui, |ui| {
                ui.label(RichText::new(format!("{}  Diagnostics & Testing", icons::CHIP)).size(16.0).strong());
                ui.add_space(6.0);
                ui.label(format!("Config Directory: {}", self.snap.config_dir));
                ui.label(format!("Detected Controllers: {}", self.snap.controllers.len()));
                ui.label(format!("Telemetry Sensors: {}", self.snap.hw_devices.len()));
                ui.add_space(8.0);
                if secondary_btn(ui, p, icons::PLUS, "Add Virtual 20-LED Strip").clicked() {
                    pending_req = Some(IpcRequest::AddVirtualStrip);
                }
            });
        });

        if let Some(req) = pending_req {
            self.dispatch(req);
        }
    }
}

impl eframe::App for RustedColorGui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker();

        // Native Wayland close/minimize-to-tray:
        // - If minimize_to_tray is enabled: exiting this --window child destroys the Wayland surface
        //   cleanly (0 GPU/VRAM, off taskbar) while the headless daemon + tray keep running.
        // - If minimize_to_tray is disabled: clicking X also tells the daemon to quit.
        let (close_req, is_minimized) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.close_requested(), vp.minimized.unwrap_or(false))
        });
        if close_req && !self.snap.minimize_to_tray {
            let _ = self.client.call(&IpcRequest::QuitDaemon);
        } else if is_minimized && self.snap.minimize_to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // No timed repaint: egui repaints on input, and the worker asks for one whenever the
        // daemon's state changes. An idle window then costs nothing.
        let p = self.theme.palette();

        // Left Primary Navigation Rail
        egui::SidePanel::left("primary_nav_rail")
            .resizable(false)
            .exact_width(205.0)
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icons::SPARKLES).size(26.0).color(p.accent));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("RustedColor").size(17.0).strong());
                        ui.label(RichText::new("Native Wayland").size(11.0).color(p.text_muted));
                    });
                });
                ui.add_space(16.0);

                self.nav_button(ui, p, Tab::Devices, icons::DEVICES, "Devices");
                ui.add_space(4.0);
                self.nav_button(ui, p, Tab::Effects, icons::AUTO_FIX, "Effects");
                ui.add_space(4.0);
                self.nav_button(ui, p, Tab::HardwareSync, icons::THERMOMETER, "Hardware Sync");
                ui.add_space(4.0);
                self.nav_button(ui, p, Tab::Profiles, icons::FOLDER_STAR, "Profiles");
                ui.add_space(4.0);
                self.nav_button(ui, p, Tab::SdkServer, icons::SERVER_NETWORK, "SDK Server");
                ui.add_space(4.0);
                self.nav_button(ui, p, Tab::Settings, icons::COG, "Settings");

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let (icon, label, next) = match self.theme {
                        AppTheme::GitHubDark => (icons::SUN, "Light Theme", AppTheme::Light),
                        AppTheme::Light => (icons::MOON, "GitHub Dark", AppTheme::GitHubDark),
                    };
                    if secondary_btn(ui, p, icon, label).clicked() {
                        self.set_theme(ctx, next);
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("{} devices active", self.snap.controllers.len()))
                            .size(11.5)
                            .color(p.text_muted),
                    );
                });
            });

        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::NONE
                    .fill(p.sidebar)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(14, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&self.status_msg).size(12.0).color(p.text_muted));
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.canvas).inner_margin(Margin::same(10)))
            .show(ctx, |ui| match self.active_tab {
                Tab::Devices => self.ui_devices(ui, p),
                Tab::Effects => self.ui_effects(ui, p),
                Tab::HardwareSync => self.ui_hardware_sync(ui, p),
                Tab::Profiles => self.ui_profiles(ui, p),
                Tab::SdkServer => self.ui_sdk_server(ui, p),
                Tab::Settings => self.ui_settings(ctx, ui, p),
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_paints_every_led_it_passed_and_skips_those_already_painted() {
        let red = RgbColor::RED;
        let mut colors = vec![RgbColor::BLACK; 10];
        // A plain click paints the one LED.
        assert_eq!(RustedColorGui::leds_to_paint(None, 4, &colors, red), vec![4]);
        // The pointer jumped from LED 4 to LED 8 between two frames: fill the gap, either way round.
        colors[4] = red;
        assert_eq!(RustedColorGui::leds_to_paint(Some(4), 8, &colors, red), vec![5, 6, 7, 8]);
        assert_eq!(RustedColorGui::leds_to_paint(Some(8), 5, &colors, red), vec![5, 6, 7, 8]);
        // Holding still on a painted LED asks for nothing, and a stale index is ignored.
        assert!(RustedColorGui::leds_to_paint(Some(4), 4, &colors, red).is_empty());
        assert_eq!(RustedColorGui::leds_to_paint(Some(8), 12, &colors, red), vec![8, 9]);
    }

    #[test]
    fn strip_x_mapping_handles_empty_zone_and_bounds() {
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(10.0, 0.0, 100.0, 0), None);
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(10.0, 0.0, 0.0, 10), None);
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(10.0, 0.0, -5.0, 10), None);
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(0.0, 10.0, 100.0, 1), Some(0));
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(150.0, 10.0, 100.0, 1), Some(0));
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(5.0, 10.0, 100.0, 4), Some(0));
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(10.0, 10.0, 100.0, 4), Some(0));
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(36.0, 10.0, 100.0, 4), Some(1));
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(61.0, 10.0, 100.0, 4), Some(2));
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(109.0, 10.0, 100.0, 4), Some(3));
        assert_eq!(RustedColorGui::map_strip_x_to_led_idx(110.0, 10.0, 100.0, 4), Some(3));
    }

    #[test]
    fn matrix_cell_mapping_skips_gaps_and_applies_zone_offset() {
        let map = MatrixMap {
            height: 2,
            width: 3,
            map: vec![0, u32::MAX, 1, 2, 3, 99],
        };
        assert_eq!(RustedColorGui::map_matrix_cell_to_led_idx(10, &map, 0, 0, 16), Some(10));
        assert_eq!(RustedColorGui::map_matrix_cell_to_led_idx(10, &map, 0, 1, 16), None);
        assert_eq!(RustedColorGui::map_matrix_cell_to_led_idx(10, &map, 0, 2, 16), Some(11));
        assert_eq!(RustedColorGui::map_matrix_cell_to_led_idx(10, &map, 1, 0, 16), Some(12));
        assert_eq!(RustedColorGui::map_matrix_cell_to_led_idx(10, &map, 1, 2, 16), None);
        assert_eq!(RustedColorGui::map_matrix_cell_to_led_idx(10, &map, 2, 0, 16), None);
        let empty = MatrixMap { height: 0, width: 0, map: vec![] };
        assert_eq!(RustedColorGui::map_matrix_cell_to_led_idx(0, &empty, 0, 0, 16), None);
    }
}
