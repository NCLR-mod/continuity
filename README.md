# Continuity for Horizon / NCLR

Continuity ported from `PepperCode1/Continuity` 3.0.1 (`LGPL-3.0-only`, Minecraft 26.3 / Java 25 source in `../continuity-src`).

## What this mod provides

Continuity enables resource packs that use the OptiFine / Continuity formats:

- **Connected textures** — `assets/<namespace>/optifine/ctm/**/*.properties`, including `ctm`, `ctm_compact`, `horizontal`, `vertical`, `horizontal+vertical`, `vertical+horizontal`, `top`, `random`, `repeat`, `fixed`, the overlay forms (`overlay`, `overlay_ctm`, `overlay_random`, `overlay_repeat`, `overlay_fixed`, `overlay_horizontal`, `overlay_vertical`, ...), `connect=block|tile|state`, `connectBlocks`, `connectTiles`, `biomes`, `heights`, `weights`, `innerSeams`, `symmetry`, `linked`, `randomLoops`, `tintIndex`, `tintBlock`, `layer=translucent`.
- **Emissive textures** — `suffix.emissive` from `optifine/emissive.properties` (default `_e`), for block textures (terrain) and entity textures.
- **Custom block layers** — `layer=translucent` / cutout block layers from CTM rules.
- **Glass pane culling** — inner faces between vertically stacked, CTM-connected glass panes.

Horizon's renderer already implements the OptiFine CTM and emissive specifications natively
(`horizon-optifine`, `horizon-client-render/src/connected.rs`,
`horizon-client-render/src/native_emissive.rs`), reading every active resource pack and mod
namespace. This mod ports what the Fabric mod added around that engine support:

1. It bundles Continuity's two built-in resource packs unchanged:
   - **Default Connected Textures** (`assets/continuity/resourcepacks/default`) — connected glass,
     sandstone and bookshelves.
   - **Glass Pane Culling Fix** (`assets/continuity/resourcepacks/glass_pane_culling_fix`) —
     removes inner faces of glass-pane arms/posts.
2. It registers both packs with `add_pack_finders`, so they appear in **Options → Resource Packs**
   as built-in packs, exactly like the Fabric mod's `ResourceLoader.registerBuiltinPack(...,
   PackActivationType.NORMAL)`. Enable either pack to use it.
3. It ships Continuity's translation strings and icon so the pack names and descriptions
   (`resourcePack.continuity.*`) are localized.

Any active third-party resource pack with OptiFine CTM / emissive files works without enabling
these bundled packs, because the engine reads those files directly.

## Known differences from the Fabric mod

- No Mod Menu / Sodium config screen: Horizon has no mod-config GUI hook. The engine has no
  user-facing switches for CTM or emissive either, so `connected_textures` / `emissive_textures`
  toggles from `continuity.json` are not exposed. Turn the bundled packs on/off in Resource Packs,
  or disable the mod, to control the built-in packs.
- Item-model emissive overlays (Continuity's `CuboidItemModelWrapper` mixin) are not implemented:
  Horizon's terrain emissive support covers block and entity textures, not item geometry.
- Continuity's `resourceCondition=` key is not evaluated by the engine's CTM parser; the bundled
  default pack only uses it to check vanilla textures which are present, so the default pack is
  unaffected. Packs relying on `resourceCondition` to hide rules when a texture is absent may
  still apply those rules.
- The original Fabric mixin/API classes (`CtmLoaderRegistry`, `QuadProcessor`, ...) are Java-side
  extension points and are not reproduced; Horizon mods use the engine's built-in CTM reader.

## Build

The project is built from a copy inside the Horizon checkout with `cargo-horizon-mod`:

```sh
cp -R ~/111/continuity-horizon ~/horizon/zz-continuity
cd ~/horizon/zz-continuity
~/horizon/target/fast/cargo-horizon-mod build
~/horizon/target/fast/cargo-horizon-mod check
```
## 配置、API 与渲染扩展（Horizon 移植版新增）

- 配置项：`connected_textures`、`emissive_textures`、`custom_block_layers`、`glass_pane_culling`、`default_connected_textures`、`glass_pane_culling_pack`，以及规则选项 `ctm_method_override`（auto/ctm/horizontal/vertical/overlay/repeat/random）、`emissive_strength`（0–4）、`max_emissive_layers`（0–32）、`overlay_mode`（overlay_last/overlay_first/target_only）、`emissive_tint`（颜色）。全部注册为 Horizon 模组设置（Mod Menu 风格设置页可见）。
- 游戏内配置页：默认按 `K` 打开 Continuity 配置屏幕（`mod_screen_open("continuity")`），逐项切换开关、循环切换枚举、调整数值和颜色，支持 Reset Defaults / Done，Esc 关闭；改动即写入设置并热更新缓存。
- 关闭连接纹理会隐藏内置默认连接纹理包，关闭玻璃板剔除会隐藏内置玻璃板修复包。
- 公共 API（`src/api.rs`）：`CtmLoaderRegistry`（注册/调用自定义 CTM 加载器，内置 `continuity:connected_overlay`、`continuity:horizontal`、`continuity:vertical`）、`EmissiveSpriteApi`（注册基础/发光贴图对，接入 `emissive` 钩子，受 `max_emissive_layers` 限制）、`ProcessingDataProvider`（按名称提供像素瓦片，内置 `continuity:glass/stone/sandstone/bookshelf/glow`）、`QuadProcessor`（瓦片与方块面 UV 处理器：`identity/rotate90/flip_h/flip_v/invert/glow/tint/repeat_2x2/outline`）。
- 精灵拼接：注册自定义 sprite source `continuity:quad`，在 atlas 定义 JSON 中写 `{"type":"continuity:quad","sprite":"ns:block/foo","tile":"continuity:glass","loader":"continuity:connected_overlay","processors":["glow","rotate90"],"tint":16777215}`，按 CTM 加载器与 QuadProcessor 链生成像素并拼进图集；`register_runtime_sprites` 同时拼入 `continuity:gui/emissive_dot`（内置 PNG 编码器生成）。
- 方块面生成：注册自定义 model loader `continuity:cube`，模型 JSON 写 `{"loader":"continuity:cube","textures":{"all":"ns:block/foo"},"faces":"all|sides|top_bottom|north,south","texture":"all","processors":["flip_h"],"tint_index":-1}`，生成六面方块四边形并对其 UV 跑 QuadProcessor。
- 物品模型光照：注册 item tint source `continuity:emissive`，物品模型 `tints` 写 `{"type":"continuity:emissive"}`（可选 `"tint": 16777215`），按 `emissive_tint` 与 `emissive_strength` 返回 ARGB 颜色。
