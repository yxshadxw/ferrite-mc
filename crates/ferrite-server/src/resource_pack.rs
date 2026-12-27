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
        let text = serde_json::from_str::<String>(prompt).unwrap_or_else(|_| prompt.to_owned());
        Some(NetworkText::Plain(text))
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
