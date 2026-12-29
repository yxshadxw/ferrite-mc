//! Initial Ferrite imports. Vanilla Anvil records remain independent after publication.
//! Only the offline copy gets these files. The live save paths are unchanged.
use super::{fixes::text, *};
use ferrite_nbt::List;

pub(super) fn command_state(data: &Compound) -> Compound {
    let mut out = Compound::new();
    if let Some(Tag::List(List::Compound(objectives))) = data.get("Objectives") {
        let entries = objectives
            .iter()
            .map(|obj| {
                let name = text(obj, "Name");
                let criteria = match text(obj, "CriteriaName") {
                    "" => "dummy",
                    s => s,
                };
                let label = records::message::flat(obj.get("DisplayName"));
                let display = if label.is_empty() { name } else { &label };
                let render = i32::from(text(obj, "RenderType") == "hearts");
                [
                    ("name".into(), name.into()),
                    ("criteria".into(), criteria.into()),
                    ("display".into(), display.into()),
                    ("render".into(), render.into()),
                ]
                .into_iter()
                .collect()
            })
            .collect();
        out.insert("objectives".into(), Tag::List(List::Compound(entries)));
    }
    if let Some(Tag::List(List::Compound(scores))) = data.get("PlayerScores") {
        let entries = scores
            .iter()
            .map(|s| {
                [
                    ("holder".into(), text(s, "Name").into()),
                    ("objective".into(), text(s, "Objective").into()),
                    (
                        "value".into(),
                        s.get("Score").cloned().unwrap_or(Tag::Int(0)),
                    ),
                ]
                .into_iter()
                .collect()
            })
            .collect();
        out.insert("scores".into(), Tag::List(List::Compound(entries)));
    }
    out
}
pub(super) fn sidecar(
    tree: &Path,
    dimension: &Path,
    x: i32,
    z: i32,
    entities: &Compound,
) -> io::Result<()> {
    let root = if dimension.ends_with(metadata::OVERWORLD) {
        tree.into()
    } else if dimension.ends_with("dimensions/minecraft/the_nether") {
        tree.join("DIM-1")
    } else if dimension.ends_with("dimensions/minecraft/the_end") {
        tree.join("DIM1")
    } else {
        return Ok(());
    };
    let path = root.join(format!("entities/c.{x}.{z}.nbt"));
    super::job::write_dat(&path, "entities", entities.clone())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoreboard() {
        let Tag::Compound(c) = ferrite_nbt::snbt::parse(
            "{Objectives:[{Name:upgrade}],PlayerScores:[{Objective:upgrade,Name:Test,Score:5}]}",
        )
        .unwrap() else {
            panic!()
        };
        let state = command_state(&c);
        let Tag::List(List::Compound(scores)) = &state["scores"] else {
            panic!()
        };
        assert_eq!(scores[0]["value"], Tag::Int(5));
        assert_eq!(text(&scores[0], "holder"), "Test");
    }
    #[test]
    fn entity_roots() {
        let tmp = tempfile::tempdir().unwrap();
        for (dim, root) in [
            (metadata::OVERWORLD, ""),
            ("dimensions/minecraft/the_nether", "DIM-1"),
            ("dimensions/minecraft/the_end", "DIM1"),
        ] {
            sidecar(tmp.path(), Path::new(dim), -2, 3, &Compound::new()).unwrap();
            assert!(tmp.path().join(root).join("entities/c.-2.3.nbt").is_file());
        }
    }
}
