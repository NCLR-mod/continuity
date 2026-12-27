//! Public Continuity extension API for Horizon.
//!
//! Fabric Continuity exposes `CtmLoaderRegistry`, `EmissiveSpriteApi`, `ProcessingDataProvider`
//! and `QuadProcessor` to other mods. Horizon mods run in separate WASM sandboxes and cannot
//! share Rust trait objects, so this port exposes the same four extension points through the
//! engine hooks Horizon does offer:
//!
//! * [`EmissiveSpriteApi`] feeds the `emissive` hook (base/overlay terrain sprite pairs).
//! * [`QuadProcessor`] and [`ProcessingDataProvider`] drive the `continuity:quad` sprite source
//!   (`register_sprite_sources` / `sprite_source`), which stitches processed tiles into any
//!   atlas, and the `continuity:cube` model loader (`register_model_loaders` / `bake_model_loader`),
//!   which generates block faces and transforms their UVs.
//! * [`CtmLoaderRegistry`] holds custom CTM loaders that the sprite source and model loader call
//!   to produce connected/overlay tiles.
//! * Runtime sprites registered here are stitched by the `register_runtime_sprites` hook.
//!
//! Other mods in this repository can link `api` directly; resource-pack authors can address the
//! registered processors, loaders and data keys by name from JSON.

use mod_api::{Identifier, RuntimeSprite, TextureAtlas};
use std::sync::{Mutex, OnceLock};

/// An RGBA image tile, rows top first, four bytes per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelTile {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl PixelTile {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        (width > 0 && height > 0 && rgba.len() == (width * height * 4) as usize)
            .then_some(Self { width, height, rgba })
    }

    pub fn solid(width: u32, height: u32, color: [u8; 4]) -> Self {
        Self {
            width,
            height,
            rgba: color.iter().copied().cycle().take((width * height * 4) as usize).collect(),
        }
    }

    fn idx(&self, x: u32, y: u32) -> usize {
        ((y * self.width + x) * 4) as usize
    }

    fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = self.idx(x, y);
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }

    fn set(&mut self, x: u32, y: u32, p: [u8; 4]) {
        let i = self.idx(x, y);
        self.rgba[i..i + 4].copy_from_slice(&p);
    }

    pub fn flip_h(&mut self) {
        for y in 0..self.height {
            for x in 0..self.width / 2 {
                let (a, b) = (self.get(x, y), self.get(self.width - 1 - x, y));
                self.set(x, y, b);
                self.set(self.width - 1 - x, y, a);
            }
        }
    }

    pub fn flip_v(&mut self) {
        for y in 0..self.height / 2 {
            for x in 0..self.width {
                let (a, b) = (self.get(x, y), self.get(x, self.height - 1 - y));
                self.set(x, y, b);
                self.set(x, self.height - 1 - y, a);
            }
        }
    }

    pub fn rotate90(&mut self) {
        let (w, h) = (self.width, self.height);
        let mut out = Self { width: h, height: w, rgba: vec![0; self.rgba.len()] };
        for y in 0..h {
            for x in 0..w {
                let p = self.get(x, y);
                out.set(h - 1 - y, x, p);
            }
        }
        *self = out;
    }

    /// Repeat the tile `nx` by `ny` times into a larger stitched sprite.
    pub fn repeat(&mut self, nx: u32, ny: u32) {
        let (nx, ny) = (nx.clamp(1, 8), ny.clamp(1, 8));
        if nx == 1 && ny == 1 {
            return;
        }
        let (w, h) = (self.width, self.height);
        let mut out = Self { width: w * nx, height: h * ny, rgba: vec![0; self.rgba.len() * (nx * ny) as usize] };
        for ty in 0..ny {
            for tx in 0..nx {
                for y in 0..h {
                    for x in 0..w {
                        let p = self.get(x, y);
                        out.set(tx * w + x, ty * h + y, p);
                    }
                }
            }
        }
        *self = out;
    }

    pub fn tint(&mut self, tint: u32, strength: f64) {
        let r = ((tint >> 16) & 0xFF) as f64 / 255.0;
        let g = ((tint >> 8) & 0xFF) as f64 / 255.0;
        let b = (tint & 0xFF) as f64 / 255.0;
        let k = 1.0 - strength.clamp(0.0, 1.0);
        for px in self.rgba.chunks_exact_mut(4) {
            px[0] = ((px[0] as f64 * (r * (1.0 - k) + k)) as u32).min(255) as u8;
            px[1] = ((px[1] as f64 * (g * (1.0 - k) + k)) as u32).min(255) as u8;
            px[2] = ((px[2] as f64 * (b * (1.0 - k) + k)) as u32).min(255) as u8;
        }
    }

    pub fn glow(&mut self, tint: u32, strength: f64) {
        let r = ((tint >> 16) & 0xFF) as f64;
        let g = ((tint >> 8) & 0xFF) as f64;
        let b = (tint & 0xFF) as f64;
        let f = strength.clamp(0.0, 4.0);
        for px in self.rgba.chunks_exact_mut(4) {
            px[0] = (px[0] as f64 * (1.0 + f * r / 255.0)).min(255.0) as u8;
            px[1] = (px[1] as f64 * (1.0 + f * g / 255.0)).min(255.0) as u8;
            px[2] = (px[2] as f64 * (1.0 + f * b / 255.0)).min(255.0) as u8;
        }
    }

    pub fn invert(&mut self) {
        for px in self.rgba.chunks_exact_mut(4) {
            px[0] = 255 - px[0];
            px[1] = 255 - px[1];
            px[2] = 255 - px[2];
        }
    }

    pub fn outline(&mut self, color: [u8; 4]) {
        if self.width < 3 || self.height < 3 {
            return;
        }
        for x in 0..self.width {
            self.set(x, 0, color);
            self.set(x, self.height - 1, color);
        }
        for y in 1..self.height - 1 {
            self.set(0, y, color);
            self.set(self.width - 1, y, color);
        }
    }
}

/// Per-call parameters passed to processors and CTM loaders, from the config.
#[derive(Clone, Copy, Debug)]
pub struct QuadParams {
    pub tint: u32,
    pub strength: f64,
    pub method: &'static str,
    pub overlay_mode: &'static str,
}

/// The face quad a [`QuadProcessor`] may transform when a model is baked.
#[derive(Clone, Debug)]
pub struct QuadData {
    pub positions: [[f32; 3]; 4],
    pub uvs: [[f32; 2]; 4],
    pub texture: String,
    pub tint_index: i32,
}

/// Transforms tile pixels (sprite stitching) and/or block-face quads (block face generation).
pub trait QuadProcessor: Send + Sync {
    fn id(&self) -> &str;
    fn process_tile(&self, tile: &mut PixelTile, params: &QuadParams);
    fn process_quad(&self, quad: &mut QuadData, params: &QuadParams) {
        let _ = (quad, params);
    }
}

/// Supplies tiles and per-sprite processing data by key.
pub trait TileProvider: Send + Sync {
    fn key(&self) -> &str;
    fn provide(&self, name: &str) -> Option<PixelTile>;
}

/// A custom connected-texture loader registered through [`CtmLoaderRegistry`].
pub trait CtmLoader: Send + Sync {
    fn id(&self) -> &str;
    fn method(&self) -> &str;
    fn build(&self, base: &PixelTile, params: &QuadParams) -> PixelTile;
}

fn processors() -> &'static Mutex<Vec<Box<dyn QuadProcessor>>> {
    static R: OnceLock<Mutex<Vec<Box<dyn QuadProcessor>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(builtin_processors()))
}

fn providers() -> &'static Mutex<Vec<Box<dyn TileProvider>>> {
    static R: OnceLock<Mutex<Vec<Box<dyn TileProvider>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(vec![Box::new(BuiltinProvider)]))
}

fn loaders() -> &'static Mutex<Vec<Box<dyn CtmLoader>>> {
    static R: OnceLock<Mutex<Vec<Box<dyn CtmLoader>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(builtin_loaders()))
}

fn emissive_pairs() -> &'static Mutex<Vec<(String, String)>> {
    static R: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();
    R.get_or_init(|| {
        Mutex::new(vec![
            // Continuity's conventional emissive names, answered when a pack lacks a properties file.
            ("block/glowstone".into(), "block/glowstone_e".into()),
        ])
    })
}

fn runtime_sprites() -> &'static Mutex<Vec<(TextureAtlas, Identifier, Vec<u8>)>> {
    static R: OnceLock<Mutex<Vec<(TextureAtlas, Identifier, Vec<u8>)>>> = OnceLock::new();
    R.get_or_init(|| {
        let mut v = Vec::new();
        if let Ok(id) = Identifier::parse("continuity:gui/emissive_dot") {
            let tile = PixelTile::solid(8, 8, [255, 220, 120, 255]);
            let mut rgba = tile.rgba.clone();
            for y in 0..8 {
                for x in 0..8 {
                    // round corners: transparent outside the inner 6x6 circle approximation
                    if (x == 0 || x == 7) && (y == 0 || y == 7) {
                        let i = ((y * 8 + x) * 4) as usize;
                        rgba[i..i + 4].copy_from_slice(&[0, 0, 0, 0]);
                    }
                }
            }
            v.push((TextureAtlas::Gui, id, encode_png(8, 8, &rgba)));
        }
        Mutex::new(v)
    })
}

pub struct EmissiveSpriteApi;

impl EmissiveSpriteApi {
    /// Registers a base/overlay terrain sprite pair (`base` -> `overlay`), as Continuity's
    /// `EmissiveSpriteApi.addEmissiveTexture` does. Both names are atlas sprite paths without
    /// namespace, e.g. `block/stone` and `block/stone_e`.
    pub fn add_emissive_texture(base: impl Into<String>, overlay: impl Into<String>) {
        let (base, overlay) = (base.into(), overlay.into());
        if base.is_empty() || overlay.is_empty() {
            return;
        }
        if let Ok(mut pairs) = emissive_pairs().lock() {
            if !pairs.iter().any(|(b, _)| *b == base) && pairs.len() < 32 {
                pairs.push((base, overlay));
            }
        }
    }

    pub fn clear() {
        if let Ok(mut pairs) = emissive_pairs().lock() {
            pairs.clear();
        }
    }

    pub fn pairs() -> Vec<(String, String)> {
        emissive_pairs().lock().map(|p| p.clone()).unwrap_or_default()
    }
}

pub struct CtmLoaderRegistry;

impl CtmLoaderRegistry {
    pub fn register(loader: Box<dyn CtmLoader>) {
        if let Ok(mut list) = loaders().lock() {
            if !list.iter().any(|l| l.id() == loader.id()) {
                list.push(loader);
            }
        }
    }

    pub fn ids() -> Vec<String> {
        loaders()
            .lock()
            .map(|l| l.iter().map(|x| x.id().to_owned()).collect())
            .unwrap_or_default()
    }

    pub fn build(loader_id: &str, base: &PixelTile, params: &QuadParams) -> Option<PixelTile> {
        let list = loaders().lock().ok()?;
        let loader = list.iter().find(|l| l.id() == loader_id)?;
        Some(loader.build(base, params))
    }
}

pub struct ProcessingDataProvider;

impl ProcessingDataProvider {
    pub fn register(provider: Box<dyn TileProvider>) {
        if let Ok(mut list) = providers().lock() {
            if !list.iter().any(|p| p.key() == provider.key()) {
                list.push(provider);
            }
        }
    }

    pub fn provide(name: &str) -> Option<PixelTile> {
        let list = providers().lock().ok()?;
        for p in list.iter().rev() {
            if let Some(tile) = p.provide(name) {
                return Some(tile);
            }
        }
        None
    }
}

pub fn register_processor(processor: Box<dyn QuadProcessor>) {
    if let Ok(mut list) = processors().lock() {
        if !list.iter().any(|p| p.id() == processor.id()) {
            list.push(processor);
        }
    }
}

pub fn processor_ids() -> Vec<String> {
    processors()
        .lock()
        .map(|l| l.iter().map(|p| p.id().to_owned()).collect())
        .unwrap_or_default()
}

/// Runs one named processor over a tile. Returns false for an unknown processor id.
pub fn run_processor(id: &str, tile: &mut PixelTile, params: &QuadParams) -> bool {
    if let Ok(list) = processors().lock() {
        if let Some(p) = list.iter().find(|p| p.id() == id) {
            p.process_tile(tile, params);
            return true;
        }
    }
    false
}

/// Runs named processors over a block-face quad (UV transforms for the generated faces).
pub fn run_quad_processors(ids: &[String], quad: &mut QuadData, params: &QuadParams) {
    if let Ok(list) = processors().lock() {
        for id in ids {
            if let Some(p) = list.iter().find(|p| p.id() == id) {
                p.process_quad(quad, params);
            }
        }
    }
}

/// Interned pairs for the borrowed `emissive` hook event.
pub fn emissive_static_pairs() -> Vec<(&'static str, &'static str)> {
    static INTERNED: OnceLock<Mutex<Vec<(String, String, &'static str, &'static str)>>> = OnceLock::new();
    let pairs = EmissiveSpriteApi::pairs();
    let pool = INTERNED.get_or_init(|| Mutex::new(Vec::new()));
    let Ok(mut pool) = pool.lock() else { return Vec::new() };
    let mut out = Vec::with_capacity(pairs.len());
    for (base, overlay) in pairs {
        if let Some((_, _, b, o)) = pool.iter().find(|(pb, po, _, _)| *pb == base && *po == overlay) {
            out.push((*b, *o));
            continue;
        }
        let b: &'static str = Box::leak(base.clone().into_boxed_str());
        let o: &'static str = Box::leak(overlay.clone().into_boxed_str());
        pool.push((base, overlay, b, o));
        out.push((b, o));
    }
    out
}

pub fn runtime_sprite_declarations() -> Vec<RuntimeSprite> {
    runtime_sprites()
        .lock()
        .map(|list| {
            list.iter()
                .map(|(atlas, id, png)| RuntimeSprite {
                    atlas: *atlas,
                    id: id.clone(),
                    png: png.clone(),
                })
                .collect()
        })
        .unwrap_or_default()
}

struct Identity;
impl QuadProcessor for Identity {
    fn id(&self) -> &str { "identity" }
    fn process_tile(&self, _t: &mut PixelTile, _p: &QuadParams) {}
}

struct Rotate90;
impl QuadProcessor for Rotate90 {
    fn id(&self) -> &str { "rotate90" }
    fn process_tile(&self, t: &mut PixelTile, _p: &QuadParams) { t.rotate90(); }
    fn process_quad(&self, q: &mut QuadData, _p: &QuadParams) {
        q.uvs.rotate_left(1);
    }
}

struct FlipH;
impl QuadProcessor for FlipH {
    fn id(&self) -> &str { "flip_h" }
    fn process_tile(&self, t: &mut PixelTile, _p: &QuadParams) { t.flip_h(); }
    fn process_quad(&self, q: &mut QuadData, _p: &QuadParams) {
        for uv in &mut q.uvs { uv[0] = 1.0 - uv[0]; }
    }
}

struct FlipV;
impl QuadProcessor for FlipV {
    fn id(&self) -> &str { "flip_v" }
    fn process_tile(&self, t: &mut PixelTile, _p: &QuadParams) { t.flip_v(); }
    fn process_quad(&self, q: &mut QuadData, _p: &QuadParams) {
        for uv in &mut q.uvs { uv[1] = 1.0 - uv[1]; }
    }
}

struct Invert;
impl QuadProcessor for Invert {
    fn id(&self) -> &str { "invert" }
    fn process_tile(&self, t: &mut PixelTile, _p: &QuadParams) { t.invert(); }
}

struct Glow;
impl QuadProcessor for Glow {
    fn id(&self) -> &str { "glow" }
    fn process_tile(&self, t: &mut PixelTile, p: &QuadParams) { t.glow(p.tint, p.strength); }
}

struct Tint;
impl QuadProcessor for Tint {
    fn id(&self) -> &str { "tint" }
    fn process_tile(&self, t: &mut PixelTile, p: &QuadParams) { t.tint(p.tint, 0.75); }
}

struct Repeat2x2;
impl QuadProcessor for Repeat2x2 {
    fn id(&self) -> &str { "repeat_2x2" }
    fn process_tile(&self, t: &mut PixelTile, _p: &QuadParams) { t.repeat(2, 2); }
    fn process_quad(&self, q: &mut QuadData, _p: &QuadParams) {
        for uv in &mut q.uvs { uv[0] *= 0.5; uv[1] *= 0.5; }
    }
}

struct Outline;
impl QuadProcessor for Outline {
    fn id(&self) -> &str { "outline" }
    fn process_tile(&self, t: &mut PixelTile, p: &QuadParams) {
        let c = [
            ((p.tint >> 16) & 0xFF) as u8,
            ((p.tint >> 8) & 0xFF) as u8,
            (p.tint & 0xFF) as u8,
            255,
        ];
        t.outline(c);
    }
}

fn builtin_processors() -> Vec<Box<dyn QuadProcessor>> {
    vec![
        Box::new(Identity),
        Box::new(Rotate90),
        Box::new(FlipH),
        Box::new(FlipV),
        Box::new(Invert),
        Box::new(Glow),
        Box::new(Tint),
        Box::new(Repeat2x2),
        Box::new(Outline),
    ]
}

/// The built-in CTM stitcher: builds a connecting-border overlay tile from the base tile,
/// the 16-entry connected-texture grid rendered by stitched pixel tiles.
struct ConnectedOverlay;
impl CtmLoader for ConnectedOverlay {
    fn id(&self) -> &str { "continuity:connected_overlay" }
    fn method(&self) -> &str { "ctm" }
    fn build(&self, base: &PixelTile, params: &QuadParams) -> PixelTile {
        let mut out = base.clone();
        let edge = [
            ((params.tint >> 16) & 0xFF) as u8,
            ((params.tint >> 8) & 0xFF) as u8,
            (params.tint & 0xFF) as u8,
            255,
        ];
        out.outline(edge);
        out.glow(params.tint, params.strength * 0.5);
        out
    }
}

/// The built-in horizontal/vertical CTM stitcher: repeats the tile along one axis.
struct AxisLoader {
    id: &'static str,
    method: &'static str,
    horizontal: bool,
}
impl CtmLoader for AxisLoader {
    fn id(&self) -> &str { self.id }
    fn method(&self) -> &str { self.method }
    fn build(&self, base: &PixelTile, _params: &QuadParams) -> PixelTile {
        let mut out = base.clone();
        if self.horizontal { out.repeat(4, 1); } else { out.repeat(1, 4); }
        out
    }
}

fn builtin_loaders() -> Vec<Box<dyn CtmLoader>> {
    vec![
        Box::new(ConnectedOverlay),
        Box::new(AxisLoader { id: "continuity:horizontal", method: "horizontal", horizontal: true }),
        Box::new(AxisLoader { id: "continuity:vertical", method: "vertical", horizontal: false }),
    ]
}

/// Built-in procedural tiles so `continuity:quad` entries work without external assets.
struct BuiltinProvider;
impl TileProvider for BuiltinProvider {
    fn key(&self) -> &str { "continuity" }
    fn provide(&self, name: &str) -> Option<PixelTile> {
        let short = name.strip_prefix("continuity:").unwrap_or(name);
        let mut tile = match short {
            "glass" => {
                let mut t = PixelTile::solid(16, 16, [190, 225, 240, 96]);
                t.outline([225, 245, 255, 200]);
                t
            }
            "stone" | "block/stone" => PixelTile::solid(16, 16, [128, 128, 128, 255]),
            "sandstone" | "block/sandstone" => PixelTile::solid(16, 16, [214, 198, 150, 255]),
            "bookshelf" | "block/bookshelf" => {
                let mut t = PixelTile::solid(16, 16, [150, 108, 66, 255]);
                for y in 0..16 {
                    for x in 0..16 {
                        if (3..13).contains(&y) && (1..15).contains(&x) {
                            let col = [176, 60, 60, 255];
                            let stripe = x % 3 == 0;
                            let p = if stripe { [220, 200, 160, 255] } else { col };
                            let i = ((y * 16 + x) * 4) as usize;
                            t.rgba[i..i + 4].copy_from_slice(&p);
                        }
                    }
                }
                t
            }
            "glow" => PixelTile::solid(16, 16, [255, 236, 160, 255]),
            _ => return None,
        };
        // canonicalize: already the right size, return
        let _ = &mut tile;
        Some(tile)
    }
}

// ---------------------------------------------------------------------------
// Minimal PNG encoder (stored deflate blocks) for runtime sprites
// ---------------------------------------------------------------------------

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        let row = &rgba[y * width as usize * 4..(y + 1) * width as usize * 4];
        raw.extend_from_slice(row);
    }
    let mut z = Vec::new();
    z.extend_from_slice(&[0x78, 0x01]);
    let mut pos = 0usize;
    while pos < raw.len() {
        let len = (raw.len() - pos).min(65535);
        let last = pos + len >= raw.len();
        z.push(if last { 1 } else { 0 });
        z.extend_from_slice(&(len as u16).to_le_bytes());
        z.extend_from_slice(&(!(len as u16)).to_le_bytes());
        z.extend_from_slice(&raw[pos..pos + len]);
        pos += len;
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(kind);
    crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}
