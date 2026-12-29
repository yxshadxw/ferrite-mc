use ferrite_config::server_properties::ServerProperties;
use ferrite_protocol::{packets::configuration::ResourcePackPush, types::NetworkText};
use uuid::Uuid;

pub fn from_properties(props: &ServerProperties) -> anyhow::Result<Option<ResourcePackPush>> {
    let url = props.resource_pack.trim();
    if url.is_empty() {
        return Ok(None);
    }
    anyhow::ensure!(
        url.len() <= 32_767
            && !url.chars().any(char::is_whitespace)
            && !url.chars().any(char::is_control)
            && url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                .is_some_and(|host| !host.is_empty() && !host.starts_with('/')),
        "invalid resource-pack URL"
    );
    let hash = props.resource_pack_sha1.trim();
    anyhow::ensure!(
        hash.is_empty() || (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())),
        "resource-pack-sha1 must be 40 hexadecimal digits"
    );
    let id = match props.resource_pack_id.trim() {
        "" => Uuid::new_v3(&Uuid::NAMESPACE_URL, url.as_bytes()),
        id => Uuid::parse_str(id)?,
    };
    let prompt = props.resource_pack_prompt.trim();
    anyhow::ensure!(
        prompt.len() <= 8192,
        "resource-pack-prompt exceeds 8192 bytes"
    );
    let prompt = if prompt.is_empty() {
        None
    } else {
        Some(match prompt.as_bytes()[0] {
            b'{' | b'[' => NetworkText::Rich(ferrite_text::Component::from_json(prompt)?.to_nbt()),
            b'"' => NetworkText::Plain(serde_json::from_str(prompt)?),
            _ => NetworkText::Plain(prompt.to_owned()),
        })
    };
    Ok(Some(ResourcePackPush {
        id,
        url: url.to_owned(),
        hash: hash.to_ascii_lowercase(),
        required: props.require_resource_pack,
        prompt,
    }))
}

#[test]
fn resource_pack_properties_validate_ids_and_hashes() {
    let mut props = ServerProperties {
        resource_pack: "https://example.com/pack.zip".into(),
        require_resource_pack: true,
        ..ServerProperties::default()
    };
    let pack = from_properties(&props).unwrap().unwrap();
    assert!(pack.required);
    assert_eq!(from_properties(&props).unwrap().unwrap().id, pack.id);
    props.resource_pack_sha1 = "invalid".into();
    assert!(from_properties(&props).is_err());
    props.resource_pack_sha1.clear();
    props.resource_pack_id = "invalid".into();
    assert!(from_properties(&props).is_err());
}

pub fn conduct(
    dir: &std::path::Path,
) -> anyhow::Result<std::collections::BTreeMap<String, String>> {
    let mut texts = std::collections::BTreeMap::new();
    for file in std::fs::read_dir(dir)? {
        let path = file?.path();
        if path.extension().is_none_or(|ext| ext != "txt") {
            continue;
        }
        let Some(locale) = path.file_stem().and_then(|v| v.to_str()) else {
            continue;
        };
        let text = std::fs::read_to_string(&path)?;
        anyhow::ensure!(
            !text.trim().is_empty() && text.encode_utf16().count() <= 32767,
            "invalid code of conduct {}",
            path.display()
        );
        texts.insert(locale.to_ascii_lowercase(), text);
    }
    anyhow::ensure!(
        !texts.is_empty(),
        "codeofconduct requires a locale .txt file"
    );
    Ok(texts)
}

#[test]
fn component_prompt_preserves_style_and_conduct_requires_text() {
    let mut props = ServerProperties {
        resource_pack: "https://example.org/r.zip".into(),
        resource_pack_prompt: r#"{"text":"Join","color":"red"}"#.into(),
        ..Default::default()
    };
    let Some(NetworkText::Rich(ferrite_nbt::Tag::Compound(tag))) =
        from_properties(&props).unwrap().unwrap().prompt
    else {
        panic!()
    };
    assert!(tag.contains_key("color"));
    props.resource_pack_prompt = "{".into();
    assert!(from_properties(&props).is_err());
    let dir = tempfile::tempdir().unwrap();
    assert!(conduct(dir.path()).is_err());
    std::fs::write(dir.path().join("ko_kr.txt"), "규칙").unwrap();
    assert_eq!(conduct(dir.path()).unwrap()["ko_kr"], "규칙");
}
