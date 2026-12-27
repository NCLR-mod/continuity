//! Continuity port for Horizon / NCLR.
//!
//! Ported from PepperCode1/Continuity (LGPL-3.0-only). Continuity makes resource packs that
//! use the OptiFine / Continuity formats work without OptiFine: connected textures
//! (`optifine/ctm/*.properties`), emissive textures (`suffix.emissive`, default `_e`), custom
//! block layers (`layer=translucent`), and glass-pane culling between vertically stacked panes.
//!
//! Horizon's renderer already reads the OptiFine connected-texture and emissive specifications
//! natively from every active resource pack (`horizon_optifine::ctm`,
//! `horizon_optifine::emissive`, `horizon-client-render::connected`,
//! `horizon-client-render::native_emissive`), including rules in mod namespaces and Continuity's
//! extra keys such as `resourceCondition`-style conditions where they map to loaded sprites.
//! This mod ports the parts a resource pack cannot carry by itself:
//!
//! * it bundles Continuity's two built-in resource packs and registers them as built-in
//!   discoverable packs (gated by the configuration);
//! * it registers every Continuity option as a Horizon mod setting (Mod Menu style settings
//!   page) and draws its own in-game configuration screen (key `K` by default) with per-feature
//!   toggles and per-rule options;
//! * it provides the public extension points `CtmLoaderRegistry`, `EmissiveSpriteApi`,
//!   `ProcessingDataProvider` and `QuadProcessor` (see [`api`]) wired to Horizon's `emissive`,
//!   `register_sprite_sources` / `sprite_source`, `register_runtime_sprites`,
//!   `register_model_loaders` / `bake_model_loader` and `register_item_tint_sources` hooks:
//!   sprite stitching (`continuity:quad` sprite source), block face generation (`continuity:cube`
//!   model loader) and item model lighting (`continuity:emissive` item tint source).

mod api;
mod config;
mod screen;

use mod_api::{
    AddPackFindersEvent, BakeModelLoaderEvent, ClientHost, ClientTickPreEvent, Direction,
    EmissiveEvent, Flow, HostSide, Hooks, Identifier, ItemTintSourceEvent, KeyRegistration,
    ModelLoaderQuad, PackPosition, PackRegistration, PackType, RegisterItemTintSourcesEvent,
    RegisterModelLoadersEvent, RegisterRuntimeSpritesEvent, RegisterSpriteSourcesEvent,
    Registrar, RegistrationContext, ScreenKeyPressedPreEvent,
    ScreenMouseButtonPressedPreEvent, ScreenRenderPostEvent, SpriteSourceEvent,
    SpriteSourceOutput, Tag, Text,
};

const DEFAULT_PACK_LOCATION: &str = "continuity:assets/continuity/resourcepacks/default";
const PANE_FIX_PACK_LOCATION: &str =
    "continuity:assets/continuity/resourcepacks/glass_pane_culling_fix";

const SPRITE_SOURCE: &str = "continuity:quad";
const MODEL_LOADER: &str = "continuity:cube";
const ITEM_TINT_SOURCE: &str = "continuity:emissive";

#[derive(Default)]
pub struct Continuity;

fn tag_get<'a>(tag: &'a Tag, key: &str) -> Option<&'a Tag> {
    match tag {
        Tag::Compound(map) => map
            .iter()
            .find(|(k, _)| k.to_string_lossy() == key)
            .map(|(_, v)| v),
        _ => None,
    }
}

fn tag_string(tag: &Tag, key: &str) -> Option<String> {
    match tag_get(tag, key)? {
        Tag::String(s) => Some(s.to_string_lossy()),
        _ => None,
    }
}

fn tag_int(tag: &Tag, key: &str) -> Option<u32> {
    match tag_get(tag, key)? {
        Tag::Byte(v) => Some((*v as i64).max(0) as u32),
        Tag::Short(v) => Some((*v as i64).max(0) as u32),
        Tag::Int(v) => Some((*v as i64).max(0) as u32),
        Tag::Long(v) => Some((*v).max(0).min(u32::MAX as i64) as u32),
        Tag::String(s) => s.to_string_lossy().parse::<u32>().ok(),
        _ => None,
    }
}

fn tag_string_list(tag: &Tag, key: &str) -> Vec<String> {
    match tag_get(tag, key) {
        Some(Tag::List(items)) => items
            .iter()
            .filter_map(|v| match v {
                Tag::String(s) => Some(s.to_string_lossy()),
                _ => None,
            })
            .collect(),
        Some(Tag::String(s)) => s
            .to_string_lossy()
            .split(',')
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

impl Continuity {
    fn register_pack(
        event: &mut AddPackFindersEvent<'_>,
        location: &str,
        title_key: &str,
        always_active: bool,
    ) {
        let location = match Identifier::parse(location) {
            Ok(location) => location,
            Err(error) => {
                log::warn!("Continuity: bad bundled pack location {location}: {error:?}");
                return;
            }
        };
        // `add_pack_finders` is also called for the data repository; these are client resources.
        if event.packs.pack_type() != PackType::ClientResources {
            return;
        }
        let mut pack = PackRegistration::new(
            location,
            PackType::ClientResources,
            Text::translate(title_key, Vec::new()),
        );
        pack.always_active = always_active;
        pack.position = PackPosition::Top;
        if let Err(error) = event.packs.add_pack_finders(pack) {
            log::warn!("Continuity: bundled pack {title_key} was refused: {error}");
        }
    }

    fn cube_quads(faces: &str, texture: &str, processors: &[String], tint_index: i32, params: &api::QuadParams) -> Vec<ModelLoaderQuad> {
        // (positions, uvs, cull face) for each cube face, counter-clockwise seen from the front.
        let table: [(&str, [[f32; 3]; 4], [[f32; 2]; 4], Option<Direction>); 6] = [
            ("north", [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]], [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]], Some(Direction::North)),
            ("south", [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]], [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]], Some(Direction::South)),
            ("west", [[0.0, 0.0, 1.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 1.0]], [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]], Some(Direction::West)),
            ("east", [[1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]], [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]], Some(Direction::East)),
            ("down", [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]], [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]], Some(Direction::Down)),
            ("up", [[0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]], [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]], Some(Direction::Up)),
        ];
        let mut out = Vec::new();
        for (name, positions, uvs, cull) in table {
            let wanted = match faces {
                "all" | "" => true,
                "sides" => matches!(name, "north" | "south" | "west" | "east"),
                "top_bottom" => matches!(name, "up" | "down"),
                other => other.split(',').any(|f| f.trim() == name),
            };
            if !wanted {
                continue;
            }
            let mut quad = api::QuadData {
                positions,
                uvs,
                texture: texture.to_owned(),
                tint_index,
            };
            api::run_quad_processors(processors, &mut quad, params);
            out.push(ModelLoaderQuad {
                positions: quad.positions,
                uvs: quad.uvs,
                texture: quad.texture,
                cull,
                tint_index: quad.tint_index,
                shade: true,
            });
        }
        out
    }
}

#[mod_api::horizon_mod]
impl Hooks for Continuity {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        let _ = registrar.register_key_mapping(
            KeyRegistration::new(config::KEY_SCREEN, "key.keyboard.k").label("Continuity Configuration"),
        );
        for spec in config::specs() {
            if let Err(error) = registrar.register_setting(spec) {
                log::warn!("Continuity: setting refused: {error}");
            }
        }
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        screen::tick(host);
    }

    fn add_pack_finders(&self, host: HostSide<'_>, event: &mut AddPackFindersEvent<'_>) {
        let settings = match host {
            HostSide::Client(client) => config::load(client),
            HostSide::Server(_) => config::cached(),
        };
        if settings.connected_textures && settings.default_connected_textures {
            Self::register_pack(
                event,
                DEFAULT_PACK_LOCATION,
                "resourcePack.continuity.default.name",
                false,
            );
        }
        if settings.glass_pane_culling && settings.glass_pane_culling_pack {
            Self::register_pack(
                event,
                PANE_FIX_PACK_LOCATION,
                "resourcePack.continuity.glass_pane_culling_fix.name",
                false,
            );
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        screen::render(host, event);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        screen::mouse_pressed(host, event)
    }

    fn screen_key_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        screen::key_pressed(host, event)
    }

    /// Emissive texture pairs registered through [`api::EmissiveSpriteApi`], limited by the
    /// `max_emissive_layers` option and disabled when `emissive_textures` is off.
    fn emissive(&self, _host: &dyn ClientHost, event: &mut EmissiveEvent<'_>) {
        let s = config::cached();
        if !s.emissive_textures {
            return;
        }
        let limit = (s.max_emissive_layers.round() as usize).min(32);
        for (base, overlay) in api::emissive_static_pairs().into_iter().take(limit) {
            if event.layers.len() >= 32 {
                break;
            }
            event.layers.push((base, overlay));
        }
    }

    fn register_sprite_sources(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterSpriteSourcesEvent<'_>,
    ) {
        event.sources.push(SPRITE_SOURCE.into());
    }

    /// `continuity:quad` sprite source: stitches a processed CTM tile into the atlas.
    ///
    /// Atlas definition entry:
    /// `{"type": "continuity:quad", "sprite": "mymod:block/glass_ctm",
    ///   "tile": "continuity:glass", "loader": "continuity:connected_overlay",
    ///   "processors": ["glow", "rotate90"], "tint": 16777215}`
    fn sprite_source(&self, _context: &RegistrationContext, event: &mut SpriteSourceEvent<'_>) {
        if event.source != SPRITE_SOURCE {
            return;
        }
        let Some(sprite) = tag_string(event.config, "sprite").and_then(|s| Identifier::parse(&s).ok()) else {
            log::warn!("Continuity: continuity:quad source needs a valid sprite id");
            return;
        };
        let tile_name = tag_string(event.config, "tile").unwrap_or_else(|| "continuity:stone".into());
        let Some(mut tile) = api::ProcessingDataProvider::provide(&tile_name) else {
            log::warn!("Continuity: continuity:quad has no tile {tile_name}");
            return;
        };
        let s = config::cached();
        let params = api::QuadParams {
            tint: tag_int(event.config, "tint").unwrap_or(s.emissive_tint) & 0xFFFFFF,
            strength: s.emissive_strength,
            method: config::CTM_METHODS[(s.ctm_method_override as usize).min(config::CTM_METHODS.len() - 1)],
            overlay_mode: config::OVERLAY_MODES[(s.overlay_mode as usize).min(config::OVERLAY_MODES.len() - 1)],
        };
        if let Some(loader) = tag_string(event.config, "loader") {
            match api::CtmLoaderRegistry::build(&loader, &tile, &params) {
                Some(built) => tile = built,
                None => log::warn!("Continuity: unknown CTM loader {loader}"),
            }
        }
        for processor in tag_string_list(event.config, "processors") {
            if !api::run_processor(&processor, &mut tile, &params) {
                log::warn!("Continuity: unknown quad processor {processor}");
            }
        }
        event.output.push(SpriteSourceOutput::Pixels {
            sprite,
            width: tile.width,
            height: tile.height,
            rgba: tile.rgba,
        });
    }

    fn register_runtime_sprites(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterRuntimeSpritesEvent<'_>,
    ) {
        event.sprites.extend(api::runtime_sprite_declarations());
    }

    fn register_model_loaders(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterModelLoadersEvent<'_>,
    ) {
        event.loaders.push(MODEL_LOADER.into());
    }

    /// `continuity:cube` model loader: generates the six cube block faces and runs the named
    /// quad processors over their UVs. Model JSON:
    /// `{"loader": "continuity:cube", "textures": {"all": "mymod:block/x"},
    ///   "faces": "all", "texture": "all", "processors": ["flip_h"]}`
    fn bake_model_loader(&self, _context: &RegistrationContext, event: &mut BakeModelLoaderEvent<'_>) {
        if event.loader != MODEL_LOADER {
            return;
        }
        let texture = tag_string(event.config, "texture").unwrap_or_else(|| "all".into());
        let faces = tag_string(event.config, "faces").unwrap_or_else(|| "all".into());
        let processors = tag_string_list(event.config, "processors");
        let tint_index = tag_int(event.config, "tint_index").map(|v| v as i32).unwrap_or(-1);
        let s = config::cached();
        let params = api::QuadParams {
            tint: s.emissive_tint,
            strength: s.emissive_strength,
            method: config::CTM_METHODS[(s.ctm_method_override as usize).min(config::CTM_METHODS.len() - 1)],
            overlay_mode: config::OVERLAY_MODES[(s.overlay_mode as usize).min(config::OVERLAY_MODES.len() - 1)],
        };
        let quads = Self::cube_quads(&faces, &texture, &processors, tint_index, &params);
        event.quads.extend(quads);
    }

    fn register_item_tint_sources(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterItemTintSourcesEvent<'_>,
    ) {
        event.sources.push(ITEM_TINT_SOURCE.into());
    }

    /// `continuity:emissive` item tint source: item model lighting colour from the configured
    /// emissive tint and strength (`"tints": [{"type": "continuity:emissive"}]`).
    fn item_tint_source(&self, _host: &dyn ClientHost, event: &mut ItemTintSourceEvent<'_>) {
        if event.source != ITEM_TINT_SOURCE {
            return;
        }
        let s = config::cached();
        if s.emissive_textures {
            let mut argb = config::emissive_argb(s);
            if let Some(tint) = tag_int(event.config, "tint") {
                let r = (((tint >> 16) & 0xFF) as f64 * s.emissive_strength).min(255.0) as u32;
                let g = (((tint >> 8) & 0xFF) as f64 * s.emissive_strength).min(255.0) as u32;
                let b = ((tint & 0xFF) as f64 * s.emissive_strength).min(255.0) as u32;
                argb = 0xFF00_0000 | (r << 16) | (g << 8) | b;
            }
            event.color = argb;
        }
    }
}
