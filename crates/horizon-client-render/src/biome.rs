//! Biome colours from the pinned biome definitions and colormaps
//! (`Biome.getGrassColor`/`getFoliageColor`/..., `BlockTintSources`).
use crate::Result;
use horizon_core::{noise::SimplexNoise, position::BlockPos, random::LegacyRandom};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrassModifier {
    None,
    DarkForest,
    Swamp,
}
#[derive(Clone, Debug)]
pub struct SpawnEntry {
    pub entity: String,
    pub weight: u32,
    pub min: u32,
    pub max: u32,
    /// A `ConstantInt` count (sampling draws nothing).
    pub constant: bool,
}
/// A `natural_mob_spawns` / `spawn_overrides` entry list.
pub fn parse_entries(list: &Value) -> Vec<SpawnEntry> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let count = &e["count"];
            let (min, max, constant) = match count {
                Value::Number(n) => {
                    let n = n.as_u64().unwrap_or(1) as u32;
                    (n, n, true)
                }
                c if c["type"].as_str() == Some("minecraft:constant") => {
                    let n = c["value"].as_u64().unwrap_or(1) as u32;
                    (n, n, true)
                }
                c => (
                    c["min_inclusive"].as_u64().unwrap_or(1) as u32,
                    c["max_inclusive"].as_u64().unwrap_or(1) as u32,
                    false,
                ),
            };
            Some(SpawnEntry {
                entity: e["type"].as_str()?.to_owned(),
                weight: e["weight"].as_u64().unwrap_or(1) as u32,
                min,
                max,
                constant,
            })
        })
        .collect()
}
/// `MobSpawnSettings.MobSpawnCost`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnCost {
    pub energy_budget: f64,
    pub charge: f64,
}
/// The `spawn_costs` of a `natural_mob_spawns` value.
pub fn parse_costs(costs: &Value) -> HashMap<String, SpawnCost> {
    costs
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, c)| {
            (
                k.clone(),
                SpawnCost {
                    energy_budget: c["energy_budget"].as_f64().unwrap_or(0.0),
                    charge: c["charge"].as_f64().unwrap_or(0.0),
                },
            )
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct BiomeInfo {
    /// `natural_mob_spawns` by category (creature, monster, ...).
    pub spawns: HashMap<String, Vec<SpawnEntry>>,
    /// `natural_mob_spawns` spawn costs by entity type.
    pub spawn_costs: HashMap<String, SpawnCost>,
    /// The `gameplay/creature_world_gen_spawn_probability` attribute.
    pub creature_probability: f32,
    /// The `gameplay/increased_fire_burnout` attribute (jungles, swamps, peaks,
    /// mushroom fields).
    pub increased_fire_burnout: bool,
    pub name: String,
    pub temperature: f32,
    /// `temperature_modifier: frozen` (the frozen oceans).
    pub frozen: bool,
    pub downfall: f32,
    pub precipitation: bool,
    pub grass: u32,
    pub modifier: GrassModifier,
    pub foliage: u32,
    pub dry_foliage: u32,
    pub water: u32,
    pub sky: Option<u32>,
    /// The biome's own fog colour attribute; otherwise the dimension's applies.
    pub fog: Option<u32>,
    pub water_fog: u32,
    /// `BiomeGenerationSettings.features`: the placed feature ids of each
    /// `GenerationStep.Decoration` step, in order.
    pub features: Vec<Vec<String>>,
}
impl BiomeInfo {
    /// `Biome.getHeightAdjustedTemperature`: the frozen modifier, then cooler
    /// with height above `sea_level + 17`.
    pub fn temperature_at(&self, pos: BlockPos, sea_level: i32) -> f32 {
        use horizon_world::worldgen::biome_temperature::{
            BiomeTemperatureSettings, TemperatureModifier,
        };
        BiomeTemperatureSettings {
            base_temperature: self.temperature,
            modifier: if self.frozen {
                TemperatureModifier::Frozen
            } else {
                TemperatureModifier::None
            },
            has_precipitation: self.precipitation,
            downfall: self.downfall,
        }
        .height_adjusted(pos, sea_level)
    }
    /// `Biome.getPrecipitationAt` in the Overworld (sea level 63): None
    /// without precipitation, else whether it falls as snow
    /// (`getHeightAdjustedTemperature` below 0.15).
    pub fn snows_at(&self, x: i32, y: i32, z: i32) -> Option<bool> {
        self.precipitation
            .then(|| self.temperature_at(BlockPos::new(x, y, z), 63) < 0.15)
    }
}
/// The game's biomes, by id. The built-in (vanilla) biomes come first, in
/// file order, and keep their ids whatever a world's data packs do; a pack's
/// new biomes follow them (`with_packs`). Those are the client's own ids:
/// the network registry's are `registry_order`'s.
#[derive(Clone)]
pub struct Biomes {
    pub list: Vec<BiomeInfo>,
    pub index: HashMap<String, u16>,
    info_noise: SimplexNoise,
    colormaps: Arc<Colormaps>,
    /// The built-in biomes, the first of `list` unless packs replaced them.
    builtin: Arc<Vec<BiomeInfo>>,
    /// The data packs' biome files (new biomes and replaced built-in ones),
    /// for the tables that read more of a biome than `BiomeInfo` keeps.
    packs: BTreeMap<String, Arc<Value>>,
}
/// The grass, foliage and dry foliage colormaps.
struct Colormaps {
    grass: Vec<u32>,
    foliage: Vec<u32>,
    dry: Vec<u32>,
}
fn color(v: &Value) -> Option<u32> {
    match v {
        Value::String(s) => u32::from_str_radix(s.trim_start_matches('#'), 16)
            .ok()
            .map(|c| c & 0xFF_FFFF),
        Value::Number(n) => n.as_i64().map(|c| c as u32 & 0xFF_FFFF),
        _ => None,
    }
}
fn colormap(root: &Path, name: &str) -> Result<Vec<u32>> {
    let path = root.join(format!("assets/minecraft/textures/colormap/{name}.png"));
    let mut decoder = png::Decoder::new(std::io::Cursor::new(horizon_core::prepared_files::read(
        &path,
    )?));
    decoder.ignore_checksums(true);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let mut bytes = vec![0; reader.output_buffer_size().ok_or("colormap too large")?];
    let info = reader.next_frame(&mut bytes)?;
    let channels = info.color_type.samples();
    Ok(bytes[..info.buffer_size()]
        .chunks_exact(channels)
        .map(|p| u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]))
        .collect())
}
/// `GrassColor.get`/`FoliageColor.get`: temperature and downfall index a 256x256 map.
fn sample(map: &[u32], temperature: f32, downfall: f32, fallback: u32) -> u32 {
    let temperature = f64::from(temperature.clamp(0.0, 1.0));
    let downfall = f64::from(downfall.clamp(0.0, 1.0)) * temperature;
    let x = ((1.0 - temperature) * 255.0) as i32;
    let y = ((1.0 - downfall) * 255.0) as i32;
    let index = (y << 8 | x) as usize;
    map.get(index).copied().unwrap_or(fallback)
}
impl BiomeInfo {
    /// A biome file's (`worldgen/biome/<name>.json`) values, the colours it
    /// leaves out sampled from the colormaps.
    fn from_json(name: String, v: &Value, maps: &Colormaps) -> Self {
        let effects = &v["effects"];
        let attributes = &v["attributes"];
        let temperature = v["temperature"].as_f64().unwrap_or(0.5) as f32;
        let downfall = v["downfall"].as_f64().unwrap_or(0.5) as f32;
        let modifier = match effects["grass_color_modifier"].as_str() {
            Some("dark_forest") => GrassModifier::DarkForest,
            Some("swamp") => GrassModifier::Swamp,
            _ => GrassModifier::None,
        };
        let mut spawns: HashMap<String, Vec<SpawnEntry>> = HashMap::new();
        let natural = &attributes["minecraft:gameplay/natural_mob_spawns"];
        // A modifier object ({argument, modifier: overlay}) or the plain value;
        // the overlay over the dimension's empty default is the biome's value.
        let natural = if natural["argument"].is_object() {
            &natural["argument"]
        } else {
            natural
        };
        let categories = &natural["spawns_by_category"];
        for (category, entries) in categories.as_object().into_iter().flatten() {
            let list = parse_entries(entries);
            spawns.insert(category.clone(), list);
        }
        BiomeInfo {
            spawns,
            spawn_costs: parse_costs(&natural["spawn_costs"]),
            creature_probability:
                attributes["minecraft:gameplay/creature_world_gen_spawn_probability"]
                    .as_f64()
                    .unwrap_or(0.1) as f32,
            increased_fire_burnout: attributes["minecraft:gameplay/increased_fire_burnout"]
                .as_bool()
                .unwrap_or(false),
            temperature,
            frozen: v["temperature_modifier"].as_str() == Some("frozen"),
            downfall,
            precipitation: v["has_precipitation"].as_bool().unwrap_or(true),
            grass: color(&effects["grass_color"])
                .unwrap_or_else(|| sample(&maps.grass, temperature, downfall, 0xFF00FF)),
            modifier,
            foliage: color(&effects["foliage_color"])
                .unwrap_or_else(|| sample(&maps.foliage, temperature, downfall, 0x48B518)),
            dry_foliage: color(&effects["dry_foliage_color"])
                .unwrap_or_else(|| sample(&maps.dry, temperature, downfall, 0x5D4930)),
            water: color(&effects["water_color"]).unwrap_or(0x3F76E4),
            sky: color(&attributes["minecraft:visual/sky_color"]),
            fog: color(&attributes["minecraft:visual/fog_color"]),
            water_fog: color(&attributes["minecraft:visual/water_fog_color"]).unwrap_or(0x050533),
            features: v["features"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|step| {
                    step.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .collect(),
            name,
        }
    }
}
/// `Identifier.compareTo`: the path first, then the namespace.
pub fn identifier_order(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(id: &str) -> (&str, &str) {
        let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
        (path, ns)
    }
    split(a).cmp(&split(b))
}
impl Biomes {
    pub fn load(root: &Path) -> Result<Self> {
        let maps = Colormaps {
            grass: colormap(root, "grass")?,
            foliage: colormap(root, "foliage")?,
            dry: colormap(root, "dry_foliage")?,
        };
        // The folder's own files (not its subfolders'), by file name: through `json_folder`,
        // from the prepared data file when there is one.
        let folder = horizon_world::json_folder::read(&root.join("data/minecraft/worldgen/biome"))?;
        let mut files: Vec<_> = folder
            .files
            .iter()
            .filter(|f| !f.name.contains('/'))
            .collect();
        files.sort_by_cached_key(|f| format!("{}.json", f.name));
        let mut list = Vec::with_capacity(files.len());
        for file in files {
            let v: Value = horizon_world::json_file::parse(&file.path, file.bytes()?)?;
            list.push(BiomeInfo::from_json(
                format!("minecraft:{}", file.name),
                &v,
                &maps,
            ));
        }
        let mut index = HashMap::with_capacity(list.len());
        for (i, b) in list.iter().enumerate() {
            index.insert(b.name.clone(), i as u16);
        }
        Ok(Self {
            builtin: Arc::new(list.clone()),
            list,
            index,
            colormaps: Arc::new(maps),
            packs: BTreeMap::new(),
            info_noise: SimplexNoise::with_skipped_offsets(&mut LegacyRandom::new(2345), true),
        })
    }
    /// The built-in biomes with a world's data packs' biome files (id →
    /// JSON) over them, as `RegistryDataLoader` builds the registry: a file
    /// for a built-in biome replaces it, keeping its id, and new biomes join
    /// after the built-in ones, in registry order. Starts from the built-in
    /// table whatever packs `self` has.
    pub fn with_packs<'a>(&self, files: impl IntoIterator<Item = (&'a str, &'a Value)>) -> Self {
        let mut out = self.builtin_only();
        let mut files: Vec<(&str, &Value)> = files.into_iter().collect();
        files.sort_by(|a, b| identifier_order(a.0, b.0));
        for (name, json) in files {
            let info = BiomeInfo::from_json(name.to_owned(), json, &out.colormaps);
            match out.index.get(name) {
                Some(&id) => out.list[usize::from(id)] = info,
                None if out.list.len() < usize::from(u16::MAX) => {
                    out.index.insert(name.to_owned(), out.list.len() as u16);
                    out.list.push(info);
                }
                None => continue,
            }
            out.packs.insert(name.to_owned(), Arc::new(json.clone()));
        }
        out
    }
    /// The built-in biomes alone: this table without what packs gave it.
    pub fn builtin_only(&self) -> Self {
        if self.packs.is_empty() {
            return self.clone();
        }
        let list = self.builtin.to_vec();
        let builtin = list.len();
        let mut index = self.index.clone();
        index.retain(|_, id| usize::from(*id) < builtin);
        Self {
            list,
            index,
            info_noise: self.info_noise.clone(),
            colormaps: self.colormaps.clone(),
            builtin: self.builtin.clone(),
            packs: BTreeMap::new(),
        }
    }
    /// The data pack file a world's biome `name` came from, if a pack added
    /// or replaced it.
    pub fn pack_file(&self, name: &str) -> Option<&Value> {
        self.packs.get(name).map(|v| &**v)
    }
    /// Whether data packs added or replaced any biome.
    #[inline]
    pub fn has_packs(&self) -> bool {
        !self.packs.is_empty()
    }
    /// The biome names in the network registry's order: `RegistryDataLoader`
    /// sorts a registry's files by `Identifier` (path, then namespace).
    pub fn registry_order(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.list.iter().map(|b| b.name.as_str()).collect();
        names.sort_by(|a, b| identifier_order(a, b));
        names
    }
    #[inline]
    pub fn id(&self, name: &str) -> u16 {
        self.index
            .get(name)
            .or_else(|| self.index.get("minecraft:plains"))
            .copied()
            .unwrap_or(0)
    }
    /// Whether the game has the biome `name`.
    #[inline]
    pub fn contains(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }
    #[inline]
    pub fn get(&self, id: u16) -> &BiomeInfo {
        &self.list[usize::from(id).min(self.list.len() - 1)]
    }
    #[inline]
    pub fn grass(&self, id: u16, x: f64, z: f64) -> u32 {
        let b = self.get(id);
        match b.modifier {
            GrassModifier::None => b.grass,
            GrassModifier::DarkForest => ((b.grass & 0xFE_FEFE) + 0x28_340A) >> 1,
            GrassModifier::Swamp => {
                if f64::from(self.info_noise.get2(x * 0.0225, z * 0.0225)) < -0.1 {
                    0x4C_763C
                } else {
                    0x6A_7039
                }
            }
        }
    }
}

/// A biome's colours as a mod may change them (`native_biome_colors`), each
/// 0xRRGGBB: what tints grass (before the dark forest's modifier; the swamp's
/// noise colours replace it), leaves and vines, dry foliage (leaf litter) and
/// water.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiomeColors {
    pub grass: u32,
    pub foliage: u32,
    pub dry_foliage: u32,
    pub water: u32,
}

impl Biomes {
    /// This table with each biome's colours passed through `f`, given the
    /// biome's name (`minecraft:plains`) and its colours; None when `f`
    /// changed none. Bits past 0xFFFFFF are dropped.
    pub fn with_colors(&self, mut f: impl FnMut(&str, &mut BiomeColors)) -> Option<Self> {
        let mut out: Option<Self> = None;
        for (i, b) in self.list.iter().enumerate() {
            let before = BiomeColors {
                grass: b.grass,
                foliage: b.foliage,
                dry_foliage: b.dry_foliage,
                water: b.water,
            };
            let mut colors = before;
            f(&b.name, &mut colors);
            let after = BiomeColors {
                grass: colors.grass & 0xFF_FFFF,
                foliage: colors.foliage & 0xFF_FFFF,
                dry_foliage: colors.dry_foliage & 0xFF_FFFF,
                water: colors.water & 0xFF_FFFF,
            };
            if after != before {
                let dst = &mut out.get_or_insert_with(|| self.clone()).list[i];
                dst.grass = after.grass;
                dst.foliage = after.foliage;
                dst.dry_foliage = after.dry_foliage;
                dst.water = after.water;
            }
        }
        out
    }

    /// This table (the biome files') with its colours passed through `f`, when
    /// they differ from `current`'s: what a refresh of a table already
    /// coloured by `f` once must not compound.
    pub fn recolored_from(
        &self,
        current: &Self,
        f: impl FnMut(&str, &mut BiomeColors),
    ) -> Option<Self> {
        let tints = |b: &BiomeInfo| (b.grass, b.foliage, b.dry_foliage, b.water);
        match self.with_colors(f) {
            Some(out) => {
                let same = out.list.len() == current.list.len()
                    && out
                        .list
                        .iter()
                        .zip(&current.list)
                        .all(|(a, b)| tints(a) == tints(b));
                (!same).then_some(out)
            }
            None => {
                let same = self.list.len() == current.list.len()
                    && self
                        .list
                        .iter()
                        .zip(&current.list)
                        .all(|(a, b)| tints(a) == tints(b));
                (!same).then(|| self.clone())
            }
        }
    }
}

/// A 24-bit colour as sRGB components in 0..1.
#[inline]
pub fn rgb(c: u32) -> [f32; 3] {
    [
        ((c >> 16) & 255) as f32 / 255.0,
        ((c >> 8) & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
    ]
}

/// `GaussianSampler.GAUSSIAN_SAMPLE_KERNEL`.
const GAUSSIAN_KERNEL: [f64; 7] = [0.0, 1.0, 4.0, 6.0, 4.0, 1.0, 0.0];

/// `EnvironmentAttributeProbe.tick`: `GaussianSampler.sample` over the noise
/// biomes (quart cells) around `position`, in blocks. Each biome comes once
/// with its summed weight, in the order it was first sampled, as
/// `SpatialAttributeInterpolator` keeps them (zero weights included).
pub fn gaussian_weights(
    position: [f64; 3],
    mut biome_at_quart: impl FnMut(i32, i32, i32) -> u16,
) -> Vec<(u16, f64)> {
    let p = [
        position[0] * 0.25 - 0.5,
        position[1] * 0.25 - 0.5,
        position[2] * 0.25 - 0.5,
    ];
    let integral = [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ];
    let rx = p[0] - f64::from(integral[0]);
    let ry = p[1] - f64::from(integral[1]);
    let rz = p[2] - f64::from(integral[2]);
    let axis_weights = |rel: f64| -> [f64; 6] {
        std::array::from_fn(|i| {
            let (start, end) = (GAUSSIAN_KERNEL[i + 1], GAUSSIAN_KERNEL[i]);
            start + rel * (end - start)
        })
    };
    let wx_arr = axis_weights(rx);
    let wy_arr = axis_weights(ry);
    let wz_arr = axis_weights(rz);
    let (bx, by, bz) = (integral[0] - 2, integral[1] - 2, integral[2] - 2);
    let mut weights: Vec<(u16, f64)> = Vec::with_capacity(4);
    let mut last_idx = 0usize;
    for z in 0..6 {
        let wz = wz_arr[z];
        let qz = bz + z as i32;
        for x in 0..6 {
            let wx = wx_arr[x];
            let qx = bx + x as i32;
            for y in 0..6 {
                let wy = wy_arr[y];
                let biome = biome_at_quart(qx, by + y as i32, qz);
                let w = wx * wy * wz;
                if let Some((b, total)) = weights.get_mut(last_idx)
                    && *b == biome
                {
                    *total += w;
                } else if let Some(pos) = weights.iter().position(|(b, _)| *b == biome) {
                    weights[pos].1 += w;
                    last_idx = pos;
                } else {
                    last_idx = weights.len();
                    weights.push((biome, w));
                }
            }
        }
    }
    weights
}

/// `SpatialAttributeInterpolator.applyAttributeLayer` for an RGB colour
/// (`ARGB.srgbLerp`: a component-wise lerp of the sRGB values).
#[inline]
pub fn blend_rgb(weights: &[(u16, f64)], mut value: impl FnMut(u16) -> [f32; 3]) -> [f32; 3] {
    let Some((&(first_biome, first_weight), rest)) = weights.split_first() else {
        return [0.0; 3];
    };
    let mut r = value(first_biome);
    if rest.is_empty() {
        return r;
    }
    let mut accumulated = first_weight;
    for &(biome, weight) in rest {
        let v = value(biome);
        accumulated += weight;
        let t = (weight / accumulated) as f32;
        r = [
            r[0] + (v[0] - r[0]) * t,
            r[1] + (v[1] - r[1]) * t,
            r[2] + (v[2] - r[2]) * t,
        ];
    }
    r
}

#[cfg(test)]
mod pack_tests {
    use super::*;
    use serde_json::json;

    /// A built-in table of `names` (no colormaps: sampled colours fall back).
    fn builtin(names: &[&str]) -> Biomes {
        let maps = Colormaps {
            grass: Vec::new(),
            foliage: Vec::new(),
            dry: Vec::new(),
        };
        let list: Vec<BiomeInfo> = names
            .iter()
            .map(|n| BiomeInfo::from_json((*n).to_owned(), &json!({}), &maps))
            .collect();
        Biomes {
            builtin: Arc::new(list.clone()),
            index: list
                .iter()
                .enumerate()
                .map(|(i, b)| (b.name.clone(), i as u16))
                .collect(),
            list,
            info_noise: SimplexNoise::with_skipped_offsets(&mut LegacyRandom::new(2345), true),
            colormaps: Arc::new(maps),
            packs: BTreeMap::new(),
        }
    }

    #[test]
    fn registry_order_is_path_then_namespace() {
        use std::cmp::Ordering::*;
        assert_eq!(identifier_order("minecraft:a", "minecraft:b"), Less);
        assert_eq!(identifier_order("z:a", "a:b"), Less);
        assert_eq!(identifier_order("b:same", "a:same"), Greater);
        assert_eq!(identifier_order("minecraft:a", "minecraft:a_b"), Less);
        assert_eq!(identifier_order("minecraft:a-b", "minecraft:a"), Greater);
    }

    #[test]
    fn packs_replace_in_place_and_add_after_the_builtin_biomes() {
        let base = builtin(&["minecraft:meadow", "minecraft:plains", "minecraft:river"]);
        let red = json!({"temperature": 2.0, "effects": {"water_color": "#ff0000"}});
        let hot = json!({"effects": {"grass_color": 0x123456}});
        let files = [
            ("pack:zeta", &hot),
            ("minecraft:molten_peaks", &hot),
            ("minecraft:river", &red),
        ];
        let world = base.with_packs(files);
        // The built-in ids stay; the river takes the pack's values.
        assert_eq!(world.id("minecraft:plains"), 1);
        assert_eq!(world.id("minecraft:river"), 2);
        assert_eq!(world.get(2).water, 0xFF0000);
        assert_eq!(world.get(2).temperature, 2.0);
        // New biomes follow, in registry order.
        assert_eq!(world.id("minecraft:molten_peaks"), 3);
        assert_eq!(world.id("pack:zeta"), 4);
        assert_eq!(world.get(3).grass, 0x123456);
        assert!(world.pack_file("minecraft:river").is_some());
        assert!(world.pack_file("minecraft:plains").is_none());
        // The network registry sorts every name by path, then namespace.
        assert_eq!(
            world.registry_order(),
            [
                "minecraft:meadow",
                "minecraft:molten_peaks",
                "minecraft:plains",
                "minecraft:river",
                "pack:zeta"
            ]
        );
        // Another world starts again from the built-in biomes.
        let other = world.with_packs([]);
        assert_eq!(other.list.len(), 3);
        assert!(!other.contains("minecraft:molten_peaks"));
        assert_eq!(other.get(2).water, 0x3F76E4);
        assert!(!other.has_packs());
    }
}

#[cfg(test)]
mod color_tests {
    use super::*;
    use serde_json::json;

    fn biomes() -> Biomes {
        let maps = Colormaps {
            grass: Vec::new(),
            foliage: Vec::new(),
            dry: Vec::new(),
        };
        let effects = |grass: u32, modifier: &str| {
            json!({"effects": {"grass_color": grass, "foliage_color": 0x112233,
                "dry_foliage_color": 0x445566, "water_color": 0x3F76E4,
                "grass_color_modifier": modifier}})
        };
        let list = vec![
            BiomeInfo::from_json("minecraft:plains".into(), &effects(0x91BD59, "none"), &maps),
            BiomeInfo::from_json(
                "minecraft:dark_forest".into(),
                &effects(0x91BD59, "dark_forest"),
                &maps,
            ),
        ];
        Biomes {
            builtin: Arc::new(list.clone()),
            index: list
                .iter()
                .enumerate()
                .map(|(i, b)| (b.name.clone(), i as u16))
                .collect(),
            list,
            info_noise: SimplexNoise::with_skipped_offsets(&mut LegacyRandom::new(2345), true),
            colormaps: Arc::new(maps),
            packs: BTreeMap::new(),
        }
    }

    #[test]
    fn a_change_reaches_the_tints_the_mesher_reads() {
        let autumn = biomes()
            .with_colors(|name, c| {
                c.foliage = 0xD2691E;
                if name == "minecraft:plains" {
                    c.grass = 0xBFA055;
                }
            })
            .expect("changed");
        let plains = autumn.id("minecraft:plains");
        assert_eq!(autumn.grass(plains, 0.0, 0.0), 0xBFA055);
        assert_eq!(autumn.get(plains).foliage, 0xD2691E);
        assert_eq!(autumn.get(plains).dry_foliage, 0x445566);
        assert_eq!(autumn.get(plains).water, 0x3F76E4);
        // The dark forest's modifier still darkens its (unchanged) grass:
        // ((0x91BD59 & 0xFEFEFE) + 0x28340A) >> 1.
        let dark = autumn.id("minecraft:dark_forest");
        assert_eq!(autumn.grass(dark, 0.0, 0.0), 0x5C7831);
        assert_eq!(autumn.get(dark).foliage, 0xD2691E);
    }

    #[test]
    fn no_change_gives_none_and_alpha_bits_are_dropped() {
        assert!(biomes().with_colors(|_, _| {}).is_none());
        assert!(
            biomes()
                .with_colors(|_, c| c.water |= 0xFF00_0000)
                .is_none()
        );
        let blue = biomes()
            .with_colors(|_, c| c.water = 0xFF00_00FF)
            .expect("changed");
        assert_eq!(blue.get(0).water, 0x0000FF);
    }
}

#[cfg(test)]
mod blend_tests {
    use super::*;

    #[test]
    fn one_biome_keeps_its_colour() {
        let weights = gaussian_weights([10.3, 64.0, -7.9], |_, _, _| 4);
        assert_eq!(weights.len(), 1);
        // The kernel sums to 16 per axis whatever the offset.
        assert!((weights[0].1 - 16f64.powi(3)).abs() < 1e-9);
        assert_eq!(blend_rgb(&weights, |_| [0.2, 0.4, 0.6]), [0.2, 0.4, 0.6]);
    }

    #[test]
    fn colour_changes_gradually_across_a_boundary() {
        // Biome 1 for quart x >= 0 (block x >= 0), biome 0 below.
        let at = |x: f64| {
            let w = gaussian_weights([x, 40.0, 0.0], |qx, _, _| u16::from(qx >= 0));
            blend_rgb(&w, |b| if b == 1 { [1.0, 0.0, 0.0] } else { [0.0; 3] })[0]
        };
        assert_eq!(at(-12.0), 0.0);
        assert_eq!(at(12.0), 1.0);
        // Halfway at the boundary, rising steadily through it.
        assert!((at(0.0) - 0.5).abs() < 1e-5, "{}", at(0.0));
        let mut last = 0.0;
        for i in -16..=16 {
            let v = at(f64::from(i) * 0.5);
            assert!(v >= last - 1e-6, "{v} < {last} at {i}");
            last = v;
        }
        assert!(at(-2.0) > 0.0 && at(-2.0) < 0.5);
    }
}
