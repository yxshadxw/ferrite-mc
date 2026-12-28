//! Vanilla `NoiseSpawnFinder`: the climate search that chooses where a new world's spawn
//! search starts.

use serde_json::Value;

use crate::chunk_gen::NoiseChunkGenerator;

/// One `spawn_target` entry of the noise settings: quantized `[min, max]` per climate channel,
/// in the order of [`NoiseChunkGenerator::climate_target`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpawnTarget(pub [Option<(i64, i64)>; 6]);

fn quantize(value: f32) -> i64 {
    (value * 10_000.0) as i64
}

/// Reads the `spawn_target` list of a noise settings file.
pub fn parse_spawn_targets(settings: &Value) -> Vec<SpawnTarget> {
    let Some(list) = settings["spawn_target"].as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(Value::as_object)
        .map(|entry| {
            let mut target = SpawnTarget::default();
            for (name, range) in entry {
                let channel = match name.rsplit('/').next().unwrap_or(name) {
                    "temperature" => 0,
                    "vegetation" => 1,
                    "continents" => 2,
                    "erosion" => 3,
                    "depth" => 4,
                    "ridges" => 5,
                    _ => continue,
                };
                let bounds = match range {
                    Value::Array(pair) => pair
                        .first()
                        .and_then(Value::as_f64)
                        .zip(pair.get(1).and_then(Value::as_f64)),
                    other => other.as_f64().map(|point| (point, point)),
                };
                target.0[channel] =
                    bounds.map(|(min, max)| (quantize(min as f32), quantize(max as f32)));
            }
            target
        })
        .collect()
}

fn fitness(generator: &NoiseChunkGenerator, x: i32, z: i32) -> i64 {
    // Sampled at the quart origin of the block, at y 0.
    let climate = generator.climate_target(x & !3, 0, z & !3);
    let closest = generator
        .settings
        .spawn_target
        .iter()
        .map(|target| {
            target
                .0
                .iter()
                .zip(climate)
                .filter_map(|(range, value)| {
                    let (min, max) = (*range)?;
                    let value = quantize(value);
                    let distance = (value - max).max(min - value).max(0);
                    Some(distance * distance)
                })
                .sum::<i64>()
        })
        .min()
        .unwrap_or(0);
    let from_origin = i64::from(x).pow(2) + i64::from(z).pow(2);
    closest * 2048 * 2048 + from_origin
}

fn radial_search(
    generator: &NoiseChunkGenerator,
    best: &mut (i32, i32, i64),
    max_radius: f32,
    step: f32,
) {
    let mut angle = 0.0f32;
    let mut radius = step;
    // The whole ring search stays centered on where it started.
    let (origin_x, origin_z, _) = *best;
    while radius <= max_radius {
        let x = origin_x + (f64::from(angle).sin() * f64::from(radius)) as i32;
        let z = origin_z + (f64::from(angle).cos() * f64::from(radius)) as i32;
        let score = fitness(generator, x, z);
        if score < best.2 {
            *best = (x, z, score);
        }
        angle += step / radius;
        if f64::from(angle) > std::f64::consts::TAU {
            angle = 0.0;
            radius += step;
        }
    }
}

impl NoiseChunkGenerator {
    /// The block column whose climate best matches `spawn_target`, or `(0, 0)` for noise
    /// settings without one.
    pub fn spawn_origin(&self) -> (i32, i32) {
        if self.settings.spawn_target.is_empty() {
            return (0, 0);
        }
        let mut best = (0, 0, fitness(self, 0, 0));
        radial_search(self, &mut best, 2048.0, 512.0);
        radial_search(self, &mut best, 512.0, 32.0);
        (best.0, best.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_targets_are_quantized_by_channel() {
        let settings = serde_json::json!({ "spawn_target": [{
            "minecraft:overworld/continents": [-0.11, 1.0],
            "minecraft:overworld/ridges": [-1.0, -0.16],
            "minecraft:overworld/temperature": 0.5,
        }]});
        let targets = parse_spawn_targets(&settings);
        assert_eq!(targets.len(), 1);
        assert_eq!(
            targets[0].0,
            [
                Some((5_000, 5_000)),
                None,
                Some((-1_100, 10_000)),
                None,
                None,
                Some((-10_000, -1_600)),
            ]
        );
    }
}
