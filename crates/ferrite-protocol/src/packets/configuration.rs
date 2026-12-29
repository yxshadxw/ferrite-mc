use crate::{Bound, Decode, DecodeError, Encode, Packet, RestBytes, State, VarInt};
macro_rules! fields {
    ($name:ident {$($field:ident: $ty:ty),* $(,)?}) => {
        #[derive(Debug, Clone, PartialEq)] pub struct $name { $(pub $field: $ty),* }
        impl Encode for $name { fn encode(&self, out: &mut Vec<u8>) { $(self.$field.encode(out);)* } }
        impl Decode for $name { fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> { Ok(Self { $($field: <$ty>::decode(buf)?),* }) } }
    }
}
macro_rules! packet { ($name:ident, $id:expr, $bound:ident, {$($field:ident: $ty:ty),* $(,)?}) => {
    fields!($name {$($field: $ty),*}); impl Packet for $name { const ID:i32=$id; const STATE:State=State::Configuration; const BOUND:Bound=Bound::$bound; }
}; }
fields!(KnownPack {
    namespace: String,
    id: String,
    version: String
});
fields!(Tag {name: String, entries: Vec<VarInt>});
fields!(RegistryTags {registry: String, tags: Vec<Tag>});
packet!(ClientboundKnownPacks, 15, Clientbound, {packs: Vec<KnownPack>});
/// The packs the client already has; vanilla's codec takes at most 64.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerboundKnownPacks {
    pub packs: Vec<KnownPack>,
}
impl Encode for ServerboundKnownPacks {
    fn encode(&self, out: &mut Vec<u8>) {
        self.packs.encode(out);
    }
}
impl Decode for ServerboundKnownPacks {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let count = VarInt::decode(buf)?.0;
        if !(0..=64).contains(&count) {
            return Err(DecodeError::Invalid("known pack count"));
        }
        Ok(Self {
            packs: (0..count)
                .map(|_| KnownPack::decode(buf))
                .collect::<Result<_, _>>()?,
        })
    }
}
impl Packet for ServerboundKnownPacks {
    const ID: i32 = 7;
    const STATE: State = State::Configuration;
    const BOUND: Bound = Bound::Serverbound;
}
packet!(UpdateTags, 14, Clientbound, {registries: Vec<RegistryTags>});
/// [`UpdateTags`] for a client that is playing.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayUpdateTags(pub std::sync::Arc<UpdateTags>);
impl Encode for PlayUpdateTags {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
    }
}
impl Decode for PlayUpdateTags {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        Ok(Self(std::sync::Arc::new(UpdateTags::decode(buf)?)))
    }
}
impl Packet for PlayUpdateTags {
    const ID: i32 = 137;
    const STATE: State = State::Play;
    const BOUND: Bound = Bound::Clientbound;
}
packet!(ClientboundCustomPayload, 1, Clientbound, {channel: String, data: RestBytes});
packet!(ServerboundCustomPayload, 2, Serverbound, {channel: String, data: RestBytes});
packet!(ClientboundKeepAlive, 4, Clientbound, {id: i64});
packet!(ServerboundKeepAlive, 4, Serverbound, {id: i64});
/// `RegistryData`: a registry's entry ids, each optionally with its data as a nameless network
/// NBT tag (no data means the client uses the entry from a known pack).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RegistryData {
    pub registry: String,
    pub entries: Vec<String>,
    /// Data of `entries[i]` when `Some`; entries past the end of this list have none.
    pub entry_data: Vec<Option<ferrite_nbt::Tag>>,
}
impl Encode for RegistryData {
    fn encode(&self, out: &mut Vec<u8>) {
        self.registry.encode(out);
        VarInt(self.entries.len() as i32).encode(out);
        for (index, e) in self.entries.iter().enumerate() {
            e.encode(out);
            match self.entry_data.get(index).and_then(Option::as_ref) {
                Some(tag) => {
                    true.encode(out);
                    out.extend(
                        ferrite_nbt::binary::write_network(tag)
                            .expect("registry entry NBT is encodable"),
                    );
                }
                None => false.encode(out),
            }
        }
    }
}
impl Decode for RegistryData {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let registry = String::decode(buf)?;
        let n = usize::try_from(VarInt::decode(buf)?.0)
            .map_err(|_| DecodeError::Invalid("registry length"))?;
        if n > buf.len() {
            return Err(DecodeError::Invalid("registry length"));
        }
        let mut entries = Vec::with_capacity(n);
        let mut entry_data = Vec::with_capacity(n);
        for _ in 0..n {
            entries.push(String::decode(buf)?);
            if bool::decode(buf)? {
                let (tag, used) = ferrite_nbt::binary::read_network_prefix(buf)
                    .map_err(|_| DecodeError::Invalid("invalid registry entry NBT"))?;
                *buf = &buf[used..];
                entry_data.push(Some(tag));
            } else {
                entry_data.push(None);
            }
        }
        if entry_data.iter().all(Option::is_none) {
            entry_data.clear();
        }
        Ok(Self {
            registry,
            entries,
            entry_data,
        })
    }
}
impl Packet for RegistryData {
    const ID: i32 = 7;
    const STATE: State = State::Configuration;
    const BOUND: Bound = Bound::Clientbound;
}
macro_rules! empty {
    ($name:ident, $id:literal, $bound:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name;
        impl Encode for $name {
            fn encode(&self, _: &mut Vec<u8>) {}
        }
        impl Decode for $name {
            fn decode(_: &mut &[u8]) -> Result<Self, DecodeError> {
                Ok(Self)
            }
        }
        impl Packet for $name {
            const ID: i32 = $id;
            const STATE: State = State::Configuration;
            const BOUND: Bound = Bound::$bound;
        }
    };
}
empty!(FinishConfiguration, 3, Clientbound);
empty!(AcknowledgeFinishConfiguration, 3, Serverbound);
empty!(AcceptCodeOfConduct, 9, Serverbound);
packet!(CodeOfConduct,20,Clientbound,{text:String});
packet!(ConfigCookieRequest,0,Clientbound,{key:String});
packet!(ConfigStoreCookie,11,Clientbound,{key:String,payload:Vec<u8>});
packet!(ConfigTransfer,12,Clientbound,{host:String,port:VarInt});
packet!(ConfigCookieResponse,1,Serverbound,{key:String,payload:Option<Vec<u8>>});
packet!(ConfigCustomClick,8,Serverbound,{action:super::play::CustomClickAction});
packet!(ClientInformation, 0, Serverbound, {locale:String,view_distance:i8,chat_mode:VarInt,chat_colors:bool,skin_parts:u8,main_hand:VarInt,text_filtering:bool,server_listing:bool,particle_status:VarInt});
packet!(ConfigurationDisconnect, 2, Clientbound, {reason:crate::types::PlainText});

packet!(ResourcePackPush, 9, Clientbound, {
    id: uuid::Uuid,
    url: String,
    hash: String,
    required: bool,
    prompt: Option<crate::types::NetworkText>
});
packet!(ResourcePackResponse, 6, Serverbound, {id: uuid::Uuid, action: VarInt});

#[test]
fn configuration_resource_pack_roundtrip() {
    let push = ResourcePackPush {
        id: uuid::Uuid::nil(),
        url: "https://example.com/pack.zip".into(),
        hash: String::new(),
        required: true,
        prompt: Some(crate::types::NetworkText::Plain("Pack".into())),
    };
    let mut body = Vec::new();
    push.encode(&mut body);
    assert_eq!(
        ResourcePackPush::decode(&mut body.as_slice()).unwrap(),
        push
    );
    let answer = ResourcePackResponse {
        id: push.id,
        action: VarInt(1),
    };
    body.clear();
    answer.encode(&mut body);
    assert_eq!(
        ResourcePackResponse::decode(&mut body.as_slice()).unwrap(),
        answer
    );
    assert!(ResourcePackResponse::decode(&mut &body[..16]).is_err());
}

#[test]
fn configuration_actions_roundtrip() {
    fn rt<T: Packet + Decode + PartialEq + std::fmt::Debug>(value: T) {
        let mut b = Vec::new();
        value.encode(&mut b);
        assert_eq!(T::decode(&mut b.as_slice()).unwrap(), value);
        if !b.is_empty() {
            assert!(T::decode(&mut &b[..b.len() - 1]).is_err());
        }
    }
    rt(CodeOfConduct {
        text: "rules".into(),
    });
    rt(AcceptCodeOfConduct);
    rt(ConfigCookieRequest {
        key: "test:id".into(),
    });
    rt(ConfigCookieResponse {
        key: "test:id".into(),
        payload: None,
    });
    rt(ConfigStoreCookie {
        key: "test:id".into(),
        payload: vec![7],
    });
    rt(ConfigTransfer {
        host: "localhost".into(),
        port: VarInt(25565),
    });
    rt(ConfigCustomClick {
        action: super::play::CustomClickAction {
            id: "test:x".into(),
            payload: super::play::ClickPayload(None),
        },
    });
}
