//! Continuity configuration: registered Horizon settings plus a cached snapshot for hooks
//! that run without a live client host (model baking, sprite sources).

use mod_api::{ClientHost, SettingSpec};
use std::sync::Mutex;

pub const MOD: &str = "continuity";
pub const KEY_SCREEN: &str = "config_screen";

pub const KEY_CONNECTED: &str = "connected_textures";
pub const KEY_EMISSIVE: &str = "emissive_textures";
pub const KEY_LAYERS: &str = "custom_block_layers";
pub const KEY_PANE_CULL: &str = "glass_pane_culling";
pub const KEY_DEFAULT_PACK: &str = "default_connected_textures";
pub const KEY_PANE_PACK: &str = "glass_pane_culling_pack";

pub const KEY_CTM_METHOD: &str = "ctm_method_override";
pub const KEY_EMISSIVE_STRENGTH: &str = "emissive_strength";
pub const KEY_MAX_EMISSIVE: &str = "max_emissive_layers";
pub const KEY_OVERLAY_MODE: &str = "overlay_mode";
pub const KEY_EMISSIVE_TINT: &str = "emissive_tint";

pub const CTM_METHODS: [&str; 7] = [
    "auto", "ctm", "horizontal", "vertical", "overlay", "repeat", "random",
];
pub const OVERLAY_MODES: [&str; 3] = ["overlay_last", "overlay_first", "target_only"];
pub const TINT_PRESETS: [u32; 6] = [0xFFFFFF, 0xFFE08A, 0x8AFFB0, 0x8AD8FF, 0xFF8AC8, 0xC08AFF];

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub connected_textures: bool,
    pub emissive_textures: bool,
    pub custom_block_layers: bool,
    pub glass_pane_culling: bool,
    pub default_connected_textures: bool,
    pub glass_pane_culling_pack: bool,
    pub ctm_method_override: u32,
    pub emissive_strength: f64,
    pub max_emissive_layers: f64,
    pub overlay_mode: u32,
    pub emissive_tint: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            connected_textures: true,
            emissive_textures: true,
            custom_block_layers: true,
            glass_pane_culling: true,
            default_connected_textures: true,
            glass_pane_culling_pack: true,
            ctm_method_override: 0,
            emissive_strength: 1.0,
            max_emissive_layers: 32.0,
            overlay_mode: 0,
            emissive_tint: 0xFFFFFF,
        }
    }
}

static CACHE: Mutex<Option<Settings>> = Mutex::new(None);

pub fn specs() -> Vec<SettingSpec> {
    vec![
        SettingSpec::toggle(KEY_CONNECTED, "options.continuity.connected_textures", true),
        SettingSpec::toggle(KEY_EMISSIVE, "options.continuity.emissive_textures", true),
        SettingSpec::toggle(KEY_LAYERS, "options.continuity.custom_block_layers", true),
        SettingSpec::toggle(KEY_PANE_CULL, "options.continuity.glass_pane_culling", true),
        SettingSpec::toggle(KEY_DEFAULT_PACK, "options.continuity.default_connected_textures", true),
        SettingSpec::toggle(KEY_PANE_PACK, "options.continuity.glass_pane_culling_pack", true),
        SettingSpec::choice(
            KEY_CTM_METHOD,
            "options.continuity.ctm_method_override",
            CTM_METHODS.iter().map(|m| format!("options.continuity.ctm_method.{m}")),
            0,
        ),
        SettingSpec::range(
            KEY_EMISSIVE_STRENGTH,
            "options.continuity.emissive_strength",
            0.0,
            4.0,
            0.05,
            1.0,
        ),
        SettingSpec::range(
            KEY_MAX_EMISSIVE,
            "options.continuity.max_emissive_layers",
            0.0,
            32.0,
            1.0,
            32.0,
        ),
        SettingSpec::choice(
            KEY_OVERLAY_MODE,
            "options.continuity.overlay_mode",
            OVERLAY_MODES.iter().map(|m| format!("options.continuity.overlay_mode.{m}")),
            0,
        ),
        SettingSpec::color(KEY_EMISSIVE_TINT, "options.continuity.emissive_tint", 0xFFFFFF),
    ]
}

pub fn load(host: &dyn ClientHost) -> Settings {
    let d = Settings::default();
    let s = Settings {
        connected_textures: host.setting_bool(KEY_CONNECTED).unwrap_or(d.connected_textures),
        emissive_textures: host.setting_bool(KEY_EMISSIVE).unwrap_or(d.emissive_textures),
        custom_block_layers: host.setting_bool(KEY_LAYERS).unwrap_or(d.custom_block_layers),
        glass_pane_culling: host.setting_bool(KEY_PANE_CULL).unwrap_or(d.glass_pane_culling),
        default_connected_textures: host
            .setting_bool(KEY_DEFAULT_PACK)
            .unwrap_or(d.default_connected_textures),
        glass_pane_culling_pack: host
            .setting_bool(KEY_PANE_PACK)
            .unwrap_or(d.glass_pane_culling_pack),
        ctm_method_override: host
            .setting_choice(KEY_CTM_METHOD)
            .unwrap_or(d.ctm_method_override)
            .min(CTM_METHODS.len() as u32 - 1),
        emissive_strength: host
            .setting_f64(KEY_EMISSIVE_STRENGTH)
            .unwrap_or(d.emissive_strength)
            .clamp(0.0, 4.0),
        max_emissive_layers: host
            .setting_f64(KEY_MAX_EMISSIVE)
            .unwrap_or(d.max_emissive_layers)
            .clamp(0.0, 32.0),
        overlay_mode: host
            .setting_choice(KEY_OVERLAY_MODE)
            .unwrap_or(d.overlay_mode)
            .min(OVERLAY_MODES.len() as u32 - 1),
        emissive_tint: host.setting_color(KEY_EMISSIVE_TINT).unwrap_or(d.emissive_tint) & 0xFFFFFF,
    };
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some(s);
    }
    s
}

/// The last loaded settings, or the defaults before the client loaded them.
pub fn cached() -> Settings {
    CACHE
        .lock()
        .ok()
        .and_then(|c| *c)
        .unwrap_or_default()
}

pub fn refresh(host: &dyn ClientHost) -> Settings {
    load(host)
}

fn store(host: &dyn ClientHost, key: &str, value: String) {
    host.set_setting(MOD, key, &value);
}

pub fn toggle(host: &dyn ClientHost, key: &str) {
    let mut s = load(host);
    let slot = match key {
        KEY_CONNECTED => &mut s.connected_textures,
        KEY_EMISSIVE => &mut s.emissive_textures,
        KEY_LAYERS => &mut s.custom_block_layers,
        KEY_PANE_CULL => &mut s.glass_pane_culling,
        KEY_DEFAULT_PACK => &mut s.default_connected_textures,
        KEY_PANE_PACK => &mut s.glass_pane_culling_pack,
        _ => return,
    };
    *slot = !*slot;
    store(host, key, slot.to_string());
    load(host);
}

pub fn cycle_choice(host: &dyn ClientHost, key: &str) {
    let s = load(host);
    let (next, len) = match key {
        KEY_CTM_METHOD => ((s.ctm_method_override + 1) % CTM_METHODS.len() as u32, CTM_METHODS.len()),
        KEY_OVERLAY_MODE => ((s.overlay_mode + 1) % OVERLAY_MODES.len() as u32, OVERLAY_MODES.len()),
        _ => return,
    };
    store(host, key, (next % len as u32).to_string());
    load(host);
}

pub fn step_range(host: &dyn ClientHost, key: &str, up: bool) {
    let s = load(host);
    match key {
        KEY_EMISSIVE_STRENGTH => {
            let v = (s.emissive_strength + if up { 0.05 } else { -0.05 }).clamp(0.0, 4.0);
            store(host, key, format!("{v:.2}"));
        }
        KEY_MAX_EMISSIVE => {
            let v = (s.max_emissive_layers + if up { 1.0 } else { -1.0 }).clamp(0.0, 32.0);
            store(host, key, format!("{v:.0}"));
        }
        _ => return,
    }
    load(host);
}

pub fn cycle_color(host: &dyn ClientHost) {
    let s = load(host);
    let idx = TINT_PRESETS.iter().position(|c| *c == s.emissive_tint).unwrap_or(0);
    let next = TINT_PRESETS[(idx + 1) % TINT_PRESETS.len()];
    store(host, KEY_EMISSIVE_TINT, format!("#{next:06X}"));
    load(host);
}

pub fn reset(host: &dyn ClientHost) {
    for (k, v) in [
        (KEY_CONNECTED, "true"),
        (KEY_EMISSIVE, "true"),
        (KEY_LAYERS, "true"),
        (KEY_PANE_CULL, "true"),
        (KEY_DEFAULT_PACK, "true"),
        (KEY_PANE_PACK, "true"),
        (KEY_CTM_METHOD, "0"),
        (KEY_EMISSIVE_STRENGTH, "1.00"),
        (KEY_MAX_EMISSIVE, "32"),
        (KEY_OVERLAY_MODE, "0"),
        (KEY_EMISSIVE_TINT, "#FFFFFF"),
    ] {
        store(host, k, v.to_string());
    }
    load(host);
}

/// The colour an emissive item model tint returns: the configured glow colour scaled by the
/// configured emissive strength.
pub fn emissive_argb(s: Settings) -> u32 {
    let f = s.emissive_strength.clamp(0.0, 4.0);
    let scale = |c: u32| ((c as f64 * f).min(255.0)) as u32;
    let r = scale((s.emissive_tint >> 16) & 0xFF);
    let g = scale((s.emissive_tint >> 8) & 0xFF);
    let b = scale(s.emissive_tint & 0xFF);
    0xFF00_0000 | (r << 16) | (g << 8) | b
}
