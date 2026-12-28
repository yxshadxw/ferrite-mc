//! The dimensions data packs add (`dimension/*.json`).
//!
//! They are read once, when the server starts, and are dimensions like the game's own from then
//! on: commands, portals, saved players and the region schedulers name them by
//! [`Dimension::Custom`]. Each one has the shape (height and light) of one of the game's
//! dimensions, which its dimension type selects.

use std::path::Path;
use std::sync::OnceLock;

use super::Dimension;
use serde_json::Value;

/// One dimension of a data pack.
#[derive(Debug, Clone)]
pub struct CustomDimension {
    pub key: String,
    /// The folder of its files, relative to the world.
    dir: String,
    region_dir: String,
    entity_dir: String,
    /// The dimension of the game that has the same height and light.
    pub shape: Dimension,
    pub type_id: i32,
    pub coordinate_scale: f64,
    pub sea_level: i32,
    pub generator: Value,
}

static INSTALLED: OnceLock<Vec<CustomDimension>> = OnceLock::new();

/// Dimensions are told apart by a byte, and the game's own come first.
const MOST: usize = 200;

fn installed() -> &'static [CustomDimension] {
    INSTALLED.get().map_or(&[], Vec::as_slice)
}

/// Makes `dimensions` known to the server. Only the first call has an effect.
pub(in crate::game) fn install(dimensions: Vec<CustomDimension>) {
    let _ = INSTALLED.set(dimensions);
}

/// The dimension number `at`.
pub(in crate::game) fn get(at: u8) -> &'static CustomDimension {
    &installed()[usize::from(at)]
}

pub(in crate::game) fn all() -> impl DoubleEndedIterator<Item = Dimension> + Clone {
    (0..installed().len()).map(|at| Dimension::Custom(at as u8))
}

pub(in crate::game) fn by_key(key: &str) -> Option<Dimension> {
    let at = installed().iter().position(|custom| custom.key == key)?;
    Some(Dimension::Custom(at as u8))
}

impl CustomDimension {
    pub(super) fn dir(&self) -> &str {
        &self.dir
    }

    pub(super) fn region_dir(&self) -> &str {
        &self.region_dir
    }

    pub(super) fn entity_dir(&self) -> &str {
        &self.entity_dir
    }
}

/// The JSON file of `id` in the folder `data`.
fn file(data: &Path, kind: &str, id: &str) -> Option<Value> {
    let (namespace, name) = id.split_once(':')?;
    let path = data.join(namespace).join(kind).join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The dimension of the game that is as high and as lit as `kind`, a dimension type.
fn shape_of(kind: &Value) -> Result<Dimension, String> {
    let number = |field: &str| kind[field].as_i64().unwrap_or_default();
    let is = |field: &str| kind[field].as_bool().unwrap_or_default();
    let (min_y, height) = (number("min_y"), number("height"));
    match (min_y, height, is("has_skylight"), is("has_ceiling")) {
        (-64, 384, true, false) => Ok(Dimension::Overworld),
        (0, 256, false, _) => Ok(Dimension::Nether),
        (0, 256, true, false) => Ok(Dimension::End),
        (min_y, height, sky, ceiling) => Err(format!(
            "min_y {min_y}, height {height}, has_skylight {sky} and has_ceiling {ceiling} go \
             together in no dimension of the game; only -64/384/true/false, 0/256/false and \
             0/256/true/false are supported"
        )),
    }
}

/// The dimensions among `ids` that the game does not have itself, read from the folder `data`, and
/// what is wrong with those that cannot be used. `types` are the synchronized dimension types.
pub(in crate::game) fn read(
    data: &Path,
    ids: &[String],
    types: &[String],
) -> (Vec<CustomDimension>, Vec<String>) {
    let (mut made, mut failures) = (Vec::new(), Vec::new());
    for id in ids {
        let own = Dimension::ALL.into_iter().find(|own| own.key() == id);
        match read_one(data, id, types) {
            Ok(custom) if own.is_some_and(|own| own != custom.shape) => failures.push(format!(
                "dimension {id}: the height and light of the game's own dimensions stay as they are"
            )),
            Ok(_) if own.is_some() => {}
            Ok(_) if made.len() >= MOST => {
                failures.push(format!("dimension {id}: there are too many dimensions"));
            }
            Ok(custom) => made.push(custom),
            Err(reason) => failures.push(format!("dimension {id}: {reason}")),
        }
    }
    (made, failures)
}

fn read_one(data: &Path, id: &str, types: &[String]) -> Result<CustomDimension, String> {
    let dimension = file(data, "dimension", id).ok_or("the file cannot be read")?;
    let kind = (dimension["type"].as_str())
        .map(ferrite_datapack::full_id)
        .ok_or("`type` must name a dimension type")?;
    let type_id = (types.iter().position(|name| *name == kind))
        .ok_or_else(|| format!("no dimension type `{kind}`"))? as i32;
    let kind =
        file(data, "dimension_type", &kind).ok_or_else(|| format!("no dimension type `{kind}`"))?;
    let shape = shape_of(&kind)?;
    let generator = dimension["generator"].clone();
    let settings = generator["settings"]
        .as_str()
        .map(ferrite_datapack::full_id);
    let sea_level = match &settings {
        Some(settings) => {
            let settings = file(data, "worldgen/noise_settings", settings)
                .ok_or_else(|| format!("no noise settings `{settings}`"))?;
            let number = |field: &str| settings["noise"][field].as_i64().unwrap_or_default() as i32;
            let (low, height) = (number("min_y"), number("height"));
            if low != shape.min_y() || height > shape.height() {
                return Err(format!(
                    "the noise reaches from {low} to {}, and the dimension from {} to {}",
                    low + height,
                    shape.min_y(),
                    shape.min_y() + shape.height()
                ));
            }
            settings["sea_level"].as_i64().unwrap_or_default() as i32
        }
        // `FlatLevelSource.getSeaLevel`.
        None => -63,
    };
    crate::game::rust_gen::check_generator(&generator, data)?;
    let dir = format!("dimensions/{}", id.replacen(':', "/", 1));
    Ok(CustomDimension {
        key: id.to_owned(),
        region_dir: format!("{dir}/region"),
        entity_dir: format!("{dir}/entities"),
        dir,
        shape,
        type_id,
        coordinate_scale: kind["coordinate_scale"].as_f64().unwrap_or(1.0),
        sea_level,
        generator,
    })
}
