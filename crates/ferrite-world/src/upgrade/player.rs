//! Offline companion for the JSON save read by ferrite-server/game/playerdata.
//! The vanilla NBT remains authoritative for components Ferrite cannot encode.
use super::{
    fixes::{Issues, text},
    *,
};
use ferrite_item::ItemStack;
use ferrite_nbt::List;
use serde_json::json;

fn encode(items: &mut Vec<(u8, String)>, slot: u8, c: &Compound, issues: &mut Issues) {
    if c.is_empty() {
        return;
    }
    if let Ok(stack) = ItemStack::from_nbt(c)
        && let Ok(bytes) = stack.encode_network()
    {
        items.push((slot, bytes.iter().map(|b| format!("{b:02x}")).collect()));
    } else {
        issues.add("item retained only in vanilla player NBT", text(c, "id"));
    }
}
fn slots(c: &Compound, ender: bool, issues: &mut Issues) -> Vec<(u8, String)> {
    let mut items = Vec::new();
    if let Some(Tag::List(List::Compound(entries))) =
        c.get(if ender { "EnderItems" } else { "Inventory" })
    {
        for item in entries {
            let slot = match item.get("Slot") {
                Some(Tag::Byte(i @ 0..=26)) => *i as u8,
                Some(Tag::Byte(i @ 27..=35)) if !ender => *i as u8,
                Some(Tag::Byte(i @ 100..=103)) if !ender => *i as u8 - 64,
                Some(Tag::Byte(-106)) if !ender => 40,
                _ => {
                    issues.add("unmapped inventory slot", text(item, "id"));
                    continue;
                }
            };
            encode(&mut items, slot, item, issues);
        }
    }
    if !ender && let Some(Tag::Compound(e)) = c.get("equipment") {
        for (slot, name) in [
            (36, "feet"),
            (37, "legs"),
            (38, "chest"),
            (39, "head"),
            (40, "offhand"),
        ] {
            if let Some(Tag::Compound(stack)) = e.get(name) {
                encode(&mut items, slot, stack, issues);
            }
        }
    }
    items
}
pub(super) fn export(dir: &Path, name: &str, c: &Compound, issues: &mut Issues) -> io::Result<()> {
    let Some(Tag::List(List::Double(pos))) = c.get("Pos") else {
        issues.add("no Ferrite player JSON", "missing Pos");
        return Ok(());
    };
    if pos.len() != 3 || pos.iter().any(|v| !v.is_finite()) {
        issues.add("no Ferrite player JSON", "invalid Pos");
        return Ok(());
    }
    let (yaw, pitch) = match c.get("Rotation") {
        Some(Tag::List(List::Float(v))) if v.len() == 2 => (v[0], v[1]),
        _ => (0., 0.),
    };
    let int = |key: &str, default: i32| match c.get(key) {
        Some(Tag::Int(i)) => *i,
        Some(Tag::Short(i)) => i32::from(*i),
        Some(Tag::Byte(i)) => i32::from(*i),
        _ => default,
    };
    let float = |key: &str, default: f32| match c.get(key) {
        Some(Tag::Float(n)) => *n,
        _ => default,
    };
    let dim = match text(c, "Dimension") {
        "" => "minecraft:overworld",
        d => d,
    };
    let json = json!({
        "pos":pos,"yaw":yaw,"pitch":pitch,"gamemode":int("playerGameType",0),
        "dimension":dim,"selected":int("SelectedItemSlot",0).clamp(0,8),
        "items":slots(c,false,issues),"ender_items":slots(c,true,issues),
        "seen_credits":int("seenCredits",0)!=0,"enchant_seed":int("XpSeed",0),
        "vitals":{"health":float("Health",20.),"food":int("foodLevel",20),
            "absorption":float("AbsorptionAmount",0.),"saturation":float("foodSaturationLevel",5.),
            "exhaustion":float("foodExhaustionLevel",0.),"xp_level":int("XpLevel",0),
            "xp_progress":float("XpP",0.),"xp_total":int("XpTotal",0),
            "air":int("Air",300),"fire":int("Fire",0)}
    });
    let path = dir.join("playerdata").join(name).with_extension("json");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, serde_json::to_vec(&json)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_player_inventory_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let Tag::Compound(mut c)=ferrite_nbt::snbt::parse(r#"{Pos:[1.0d,70.0d,2.0d],Inventory:[{id:"minecraft:apple",Count:3b,Slot:0b},{id:"minecraft:shield",Count:1b,Slot:-106b}]}"#).unwrap() else{panic!()};
        let mut issues = Issues::default();
        fixes::record(&mut c, fixes::Root::Player, 2860, &mut issues).unwrap();
        export(dir.path(), "u.dat", &c, &mut issues).unwrap();
        let j: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path().join("playerdata/u.json")).unwrap())
                .unwrap();
        assert_eq!(j["items"][1][0], 40);
        let hex = j["items"][0][1].as_str().unwrap();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|n| u8::from_str_radix(&hex[n..n + 2], 16).unwrap())
            .collect();
        let item = ItemStack::decode_network(&bytes).unwrap().to_nbt().unwrap();
        assert_eq!(item["count"], Tag::Int(3));
        assert_eq!(text(&item, "id"), "minecraft:apple");
    }
}
