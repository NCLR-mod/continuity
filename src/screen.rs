//! In-game Continuity configuration screen (opened with the config key, default K).
//!
//! Horizon has no ModMenu, so the port draws its own mod screen through
//! `mod_screen_open("continuity")` + `screen_render_post` and handles clicks and keys in the
//! screen input hooks. Rows mirror the registered settings in `config.rs`.

use crate::config::{
    self, Settings, CTM_METHODS, KEY_CONNECTED, KEY_CTM_METHOD, KEY_DEFAULT_PACK, KEY_EMISSIVE,
    KEY_EMISSIVE_STRENGTH, KEY_EMISSIVE_TINT, KEY_LAYERS, KEY_MAX_EMISSIVE, KEY_OVERLAY_MODE,
    KEY_PANE_CULL, KEY_PANE_PACK, MOD, OVERLAY_MODES,
};
use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{
    ClientHost, DrawContext, Flow, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenRenderPostEvent,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Toggle,
    Choice,
    Range,
    Color,
}

struct Row {
    key: &'static str,
    label: &'static str,
    kind: Kind,
}

const ROWS: [Row; 11] = [
    Row { key: KEY_CONNECTED, label: "Connected Textures", kind: Kind::Toggle },
    Row { key: KEY_EMISSIVE, label: "Emissive Textures", kind: Kind::Toggle },
    Row { key: KEY_LAYERS, label: "Custom Block Layers", kind: Kind::Toggle },
    Row { key: KEY_PANE_CULL, label: "Glass Pane Culling", kind: Kind::Toggle },
    Row { key: KEY_DEFAULT_PACK, label: "Built-in Default CTM Pack", kind: Kind::Toggle },
    Row { key: KEY_PANE_PACK, label: "Built-in Pane Fix Pack", kind: Kind::Toggle },
    Row { key: KEY_CTM_METHOD, label: "CTM Method Override", kind: Kind::Choice },
    Row { key: KEY_EMISSIVE_STRENGTH, label: "Emissive Strength", kind: Kind::Range },
    Row { key: KEY_MAX_EMISSIVE, label: "Max Emissive Layers", kind: Kind::Range },
    Row { key: KEY_OVERLAY_MODE, label: "Overlay Mode", kind: Kind::Choice },
    Row { key: KEY_EMISSIVE_TINT, label: "Emissive Item Tint", kind: Kind::Color },
];

const BG: u32 = 0xE0101014;
const PANEL: u32 = 0xF01E2228;
const ROW_BG: u32 = 0xFF2A3038;
const ROW_HOVER: u32 = 0xFF3A4654;
const ON: u32 = 0xFF4CAF50;
const OFF: u32 = 0xFF6A3A3A;
const TEXT: u32 = 0xFFF2EAD3;
const ACCENT: u32 = 0xFF7AB8FF;
const BORDER: u32 = 0xFF8A94A6;

static CLOSE_FLAG: AtomicBool = AtomicBool::new(false);

fn inside(rect: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= rect[0] && p[1] >= rect[1] && p[0] < rect[0] + rect[2] && p[1] < rect[1] + rect[3]
}

fn layout(width: f32, height: f32) -> (f32, f32, f32, f32, f32) {
    let w = (width - 40.0).min(520.0).max(280.0);
    let row_h = 20.0;
    let h = (ROWS.len() as f32) * (row_h + 3.0) + 78.0;
    let x = ((width - w) / 2.0).floor();
    let y = ((height - h) / 2.0).floor().max(4.0);
    (x, y, w, row_h, h)
}

fn row_rect(x: f32, y: f32, w: f32, row_h: f32, index: usize) -> [f32; 4] {
    [x + 8.0, y + 34.0 + index as f32 * (row_h + 3.0), w - 16.0, row_h]
}

fn buttons(x: f32, y: f32, w: f32, h: f32) -> ([f32; 4], [f32; 4]) {
    let by = y + h - 28.0;
    ([x + 10.0, by, 110.0, 18.0], [x + w - 120.0, by, 110.0, 18.0])
}

fn button(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    label: &str,
    hovered: bool,
    primary: bool,
) {
    draw.fill(rect, if primary { 0xFF2F5D8A } else { ROW_BG });
    if hovered {
        let [x, y, w, h] = rect;
        draw.fill([x, y, w, 1.0], BORDER);
        draw.fill([x, y + h - 1.0, w, 1.0], BORDER);
        draw.fill([x, y + 1.0, 1.0, h - 2.0], BORDER);
        draw.fill([x + w - 1.0, y + 1.0, 1.0, h - 2.0], BORDER);
    }
    let tw = draw.text_width(label);
    draw.text(label, [rect[0] + (rect[2] - tw) / 2.0, rect[1] + (rect[3] - 8.0) / 2.0], TEXT, false);
}

fn value_text(s: Settings, row: &Row) -> String {
    match row.key {
        KEY_CONNECTED => bool_text(s.connected_textures),
        KEY_EMISSIVE => bool_text(s.emissive_textures),
        KEY_LAYERS => bool_text(s.custom_block_layers),
        KEY_PANE_CULL => bool_text(s.glass_pane_culling),
        KEY_DEFAULT_PACK => bool_text(s.default_connected_textures),
        KEY_PANE_PACK => bool_text(s.glass_pane_culling_pack),
        KEY_CTM_METHOD => CTM_METHODS[(s.ctm_method_override as usize).min(CTM_METHODS.len() - 1)].to_string(),
        KEY_OVERLAY_MODE => OVERLAY_MODES[(s.overlay_mode as usize).min(OVERLAY_MODES.len() - 1)].to_string(),
        KEY_EMISSIVE_STRENGTH => format!("{:.2}", s.emissive_strength),
        KEY_MAX_EMISSIVE => format!("{:.0}", s.max_emissive_layers),
        KEY_EMISSIVE_TINT => format!("#{:06X}", s.emissive_tint),
        _ => String::new(),
    }
}

fn bool_text(on: bool) -> String {
    if on { "ON".into() } else { "OFF".into() }
}

fn row_on(row: &Row, s: Settings) -> bool {
    match row.key {
        KEY_CONNECTED => s.connected_textures,
        KEY_EMISSIVE => s.emissive_textures,
        KEY_LAYERS => s.custom_block_layers,
        KEY_PANE_CULL => s.glass_pane_culling,
        KEY_DEFAULT_PACK => s.default_connected_textures,
        KEY_PANE_PACK => s.glass_pane_culling_pack,
        _ => false,
    }
}

pub fn render(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if host.mod_screen() != Some(MOD) || event.screen.id != "mod" {
        return;
    }
    let [width, height] = event.draw.size();
    let mouse = event.screen.mouse;
    let (x, y, w, row_h, h) = layout(width, height);
    let s = config::cached();

    let draw = &mut *event.draw;
    draw.fill([0.0, 0.0, width, height], BG);
    draw.fill([x, y, w, h], PANEL);
    // panel border
    draw.fill([x, y, w, 1.0], BORDER);
    draw.fill([x, y + h - 1.0, w, 1.0], BORDER);
    draw.fill([x, y + 1.0, 1.0, h - 2.0], BORDER);
    draw.fill([x + w - 1.0, y + 1.0, 1.0, h - 2.0], BORDER);

    draw.text("Continuity Configuration", [x + 10.0, y + 10.0], ACCENT, false);
    draw.text("ESC / K to close", [x + 10.0, y + 21.0], 0xFF9AA4B2, false);

    for (i, row) in ROWS.iter().enumerate() {
        let rect = row_rect(x, y, w, row_h, i);
        let hover = inside(rect, mouse);
        draw.fill(rect, if hover { ROW_HOVER } else { ROW_BG });
        draw.text(row.label, [rect[0] + 5.0, rect[1] + (rect[3] - 8.0) / 2.0], TEXT, false);
        let val = value_text(s, row);
        if row.kind == Kind::Toggle {
            let tag = format!("[{}]", if row_on(row, s) { "ON" } else { "OFF" });
            let tw = draw.text_width(&tag);
            let bx = rect[0] + rect[2] - tw - 6.0;
            draw.fill(
                [bx - 3.0, rect[1] + 2.0, tw + 6.0, rect[3] - 4.0],
                if row_on(row, s) { ON } else { OFF },
            );
            draw.text(&tag, [bx, rect[1] + (rect[3] - 8.0) / 2.0], TEXT, false);
        } else {
            let tw = draw.text_width(&val);
            draw.text(&val, [rect[0] + rect[2] - tw - 8.0, rect[1] + (rect[3] - 8.0) / 2.0], ACCENT, false);
            // hit zones for range/general rows
            if hover {
                if row.kind == Kind::Choice {
                    draw.text(">", [rect[0] + rect[2] - 8.0, rect[1] + (rect[3] - 8.0) / 2.0], TEXT, false);
                } else if row.kind == Kind::Range {
                    draw.text("-", [rect[0] + rect[2] * 0.5, rect[1] + (rect[3] - 8.0) / 2.0], TEXT, false);
                    draw.text("+", [rect[0] + rect[2] - 8.0, rect[1] + (rect[3] - 8.0) / 2.0], TEXT, false);
                }
            }
        }
    }

    let (reset_rect, done_rect) = buttons(x, y, w, h);
    button(draw, reset_rect, "Reset Defaults", inside(reset_rect, mouse), false);
    button(draw, done_rect, "Done", inside(done_rect, mouse), true);
}

pub fn tick(host: &mut dyn ClientHost) {
    if host.mod_screen() != Some(MOD) {
        config::refresh(host);
        return;
    }
    if host.consume_click(MOD, config::KEY_SCREEN) || CLOSE_FLAG.swap(false, Ordering::Relaxed) {
        host.mod_screen_close(MOD);
        config::refresh(host);
    }
}

pub fn mouse_pressed(
    host: &dyn ClientHost,
    event: &mut ScreenMouseButtonPressedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some(MOD) || event.screen.id != "mod" {
        return Flow::Continue;
    }
    if event.button == 0 {
        let (rw, rh) = (event.screen.rect[2], event.screen.rect[3]);
        let (x, y, w, row_h, h) = layout(rw.max(320.0), rh.max(180.0));
        let (reset_rect, done_rect) = buttons(x, y, w, h);
        let mouse = event.screen.mouse;
        if inside(done_rect, mouse) {
            CLOSE_FLAG.store(true, Ordering::Relaxed);
            return Flow::Cancel;
        }
        if inside(reset_rect, mouse) {
            config::reset(host);
            return Flow::Cancel;
        }
        for (i, row) in ROWS.iter().enumerate() {
            let rect = row_rect(x, y, w, row_h, i);
            if inside(rect, mouse) {
                match row.kind {
                    Kind::Toggle => config::toggle(host, row.key),
                    Kind::Choice => config::cycle_choice(host, row.key),
                    Kind::Color => config::cycle_color(host),
                    Kind::Range => {
                        let up = mouse[0] >= rect[0] + rect[2] * 0.5;
                        config::step_range(host, row.key, up);
                    }
                }
                return Flow::Cancel;
            }
        }
    }
    Flow::Cancel
}

pub fn key_pressed(
    host: &dyn ClientHost,
    event: &mut ScreenKeyPressedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some(MOD) || event.screen.id != "mod" {
        return Flow::Continue;
    }
    if event.key == "key.keyboard.k" {
        CLOSE_FLAG.store(true, Ordering::Relaxed);
        return Flow::Cancel;
    }
    // Escape falls through to the game, which closes the mod screen.
    Flow::Continue
}
