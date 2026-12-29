//! Serverbound editor and UI actions. Decode the entire body before dispatch.
use super::*;
use ferrite_nbt::{Tag, binary};

pub fn valid_key(name: &str) -> bool {
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b);
    !namespace.is_empty()
        && namespace.bytes().all(valid)
        && !path.is_empty()
        && path.bytes().all(|b| valid(b) || b == b'/')
}

macro_rules! inbound {
    ($ty:ident,$id:literal,{$($field:ident:$kind:ty),* $(,)?},$p:ident,$valid:expr) => {
        #[derive(Debug,Clone,PartialEq)]
        pub struct $ty {$(pub $field:$kind),*}
        impl Encode for $ty {
            fn encode(&self,_out:&mut Vec<u8>){$(self.$field.encode(_out);)*}
        }
        impl Decode for $ty {
            fn decode(buf:&mut &[u8])->Result<Self,DecodeError>{
                let $p=Self{$($field:<$kind>::decode(buf)?),*};
                if !buf.is_empty() || !($valid){return Err(DecodeError::Invalid(stringify!($ty)))}
                Ok($p)
            }
        }
        impl Packet for $ty {
            const ID:i32=$id;
            const STATE:State=State::Play;
            const BOUND:Bound=Bound::Serverbound;
        }
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct StartConfiguration;
impl Encode for StartConfiguration {
    fn encode(&self, _: &mut Vec<u8>) {}
}
impl Decode for StartConfiguration {
    fn decode(b: &mut &[u8]) -> Result<Self, DecodeError> {
        if b.is_empty() {
            Ok(Self)
        } else {
            Err(DecodeError::Invalid("start configuration"))
        }
    }
}
impl Packet for StartConfiguration {
    const ID: i32 = 120;
    const STATE: State = State::Play;
    const BOUND: Bound = Bound::Clientbound;
}
inbound!(ConfigurationAcknowledged, 16, {}, p, true);
inbound!(EntityTagQuery,25,{transaction:VarInt,entity:VarInt},p,p.entity.0>=0);
inbound!(JigsawGenerate,27,{location:i64,levels:VarInt,keep:bool},p,(0..=7).contains(&p.levels.0));
inbound!(SetCommandMinecart,56,{entity:VarInt,command:String,track_output:bool},p,p.entity.0>=0);
inbound!(SetStructureBlock,60,{
    location:i64,action:VarInt,mode:VarInt,name:String,
    dx:i8,dy:i8,dz:i8,sx:i8,sy:i8,sz:i8,
    mirror:VarInt,rotation:VarInt,metadata:String,integrity:f32,seed:VarLong,flags:u8
},p,
    [p.action,p.mode,p.rotation].iter().all(|v|(0..4).contains(&v.0))
    && (0..3).contains(&p.mirror.0) && p.flags<16 && (0.0..=1.0).contains(&p.integrity)
    && [p.dx,p.dy,p.dz].iter().all(|n|(-48..=48).contains(n))
    && [p.sx,p.sy,p.sz].iter().all(|n|(0..=48).contains(n))
    && p.metadata.encode_utf16().count()<=128 && (p.name.is_empty()||valid_key(&p.name)));
inbound!(SetTestBlock,61,{location:i64,mode:VarInt,message:String},p,(0..4).contains(&p.mode.0));
inbound!(TestInstanceBlockAction,65,{
    location:i64,action:VarInt,test:Option<String>,sx:VarInt,sy:VarInt,sz:VarInt,
    rotation:VarInt,ignore_entities:bool,status:VarInt,error:Option<PlainText>
},p,(0..7).contains(&p.action.0) && (0..4).contains(&p.rotation.0) && (0..3).contains(&p.status.0)
    && p.test.as_deref().is_none_or(valid_key) && [p.sx,p.sy,p.sz].iter().all(|v|(0..=48).contains(&v.0)));

// OptionalVarInt uses zero for absent and entity id + 1 otherwise.
inbound!(SpectatorAction,63,{target:VarInt},p,p.target.0>=0);
inbound!(SeenAdvancements,51,{tab:Tab},p,true);
#[derive(Debug, Clone, PartialEq)]
pub struct Tab(pub Option<String>);
impl Encode for Tab {
    fn encode(&self, out: &mut Vec<u8>) {
        VarInt(i32::from(self.0.is_none())).encode(out);
        if let Some(key) = &self.0 {
            key.encode(out)
        }
    }
}
impl Decode for Tab {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        match VarInt::decode(buf)?.0 {
            0 => {
                let key = String::decode(buf)?;
                if valid_key(&key) {
                    return Ok(Self(Some(key)));
                }
            }
            1 => return Ok(Self(None)),
            _ => {}
        }
        Err(DecodeError::Invalid("advancement tab"))
    }
}

inbound!(CustomClickAction,68,{id:String,payload:ClickPayload},p,valid_key(&p.id));
#[derive(Debug, Clone, PartialEq)]
pub struct ClickPayload(pub Option<Tag>);
impl Encode for ClickPayload {
    fn encode(&self, out: &mut Vec<u8>) {
        let bytes = self
            .0
            .as_ref()
            .and_then(|t| binary::write_network(t).ok())
            .unwrap_or_else(|| vec![0]);
        VarInt(bytes.len() as i32).encode(out);
        out.extend(bytes);
    }
}
impl Decode for ClickPayload {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let len = VarInt::decode(buf)?.0;
        if !(1..=65536).contains(&len) || len as usize != buf.len() {
            return Err(DecodeError::Invalid("click payload size"));
        }
        let tag = if *buf == [0] {
            None
        } else {
            Some(binary::read_network(buf).map_err(|_| DecodeError::Invalid("click NBT"))?)
        };
        *buf = &[];
        Ok(Self(tag))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DebugSubscriptionRequest(pub Vec<VarInt>);
impl Packet for DebugSubscriptionRequest {
    const ID: i32 = 23;
    const STATE: State = State::Play;
    const BOUND: Bound = Bound::Serverbound;
}
impl Encode for DebugSubscriptionRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out)
    }
}
impl Decode for DebugSubscriptionRequest {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let count = VarInt::decode(buf)?.0;
        if !(0..=16).contains(&count) {
            return Err(DecodeError::Invalid("subscription count"));
        }
        let mut values = Vec::new();
        for _ in 0..count {
            let id = VarInt::decode(buf)?;
            if !(0..16).contains(&id.0) || values.contains(&id) {
                return Err(DecodeError::Invalid("subscription id"));
            }
            values.push(id);
        }
        if !buf.is_empty() {
            return Err(DecodeError::Invalid("subscription data"));
        }
        Ok(Self(values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check<P: Packet + Decode + PartialEq + std::fmt::Debug>(packet: P) {
        let mut bytes = Vec::new();
        packet.encode(&mut bytes);
        assert_eq!(P::decode(&mut bytes.as_slice()).unwrap(), packet);
        for end in 0..bytes.len() {
            assert!(P::decode(&mut &bytes[..end]).is_err());
        }
        bytes.push(0);
        assert!(P::decode(&mut bytes.as_slice()).is_err());
    }
    #[test]
    fn ui_packets() {
        check(StartConfiguration);
        check(ConfigurationAcknowledged {});
        check(DebugSubscriptionRequest(vec![VarInt(1), VarInt(15)]));
        check(EntityTagQuery {
            transaction: VarInt(2),
            entity: VarInt(260),
        });
        check(SeenAdvancements {
            tab: Tab(Some("minecraft:story/root".into())),
        });
        check(SeenAdvancements { tab: Tab(None) });
        check(SpectatorAction { target: VarInt(41) });
        check(CustomClickAction {
            id: "test:ok".into(),
            payload: ClickPayload(Some(Tag::Int(3))),
        });
        check(CustomClickAction {
            id: "test:no".into(),
            payload: ClickPayload(None),
        });
        assert!(Tab::decode(&mut &[2][..]).is_err());
        assert!(DebugSubscriptionRequest::decode(&mut &[1, 16][..]).is_err());
        assert!(ClickPayload::decode(&mut &[1, 99][..]).is_err());
    }
    #[test]
    fn editor_packets() {
        check(JigsawGenerate {
            location: 9,
            levels: VarInt(7),
            keep: true,
        });
        check(SetCommandMinecart {
            entity: VarInt(3),
            command: "say abc".into(),
            track_output: true,
        });
        check(SetTestBlock {
            location: 3,
            mode: VarInt(3),
            message: "test".into(),
        });
        check(TestInstanceBlockAction {
            location: 4,
            action: VarInt(2),
            test: Some("test:abc".into()),
            sx: VarInt(1),
            sy: VarInt(3),
            sz: VarInt(2),
            rotation: VarInt(0),
            ignore_entities: true,
            status: VarInt(0),
            error: None,
        });
        let mut structure = SetStructureBlock {
            location: 0,
            action: VarInt(1),
            mode: VarInt(0),
            name: "house".into(),
            dx: -3,
            dy: 1,
            dz: 2,
            sx: 3,
            sy: 4,
            sz: 5,
            mirror: VarInt(0),
            rotation: VarInt(2),
            metadata: String::new(),
            integrity: 0.8,
            seed: VarLong(-12),
            flags: 9,
        };
        check(structure.clone());
        structure.integrity = f32::NAN;
        let mut bytes = Vec::new();
        structure.encode(&mut bytes);
        assert!(SetStructureBlock::decode(&mut bytes.as_slice()).is_err());
        assert!(JigsawGenerate::decode(&mut &[0, 0, 0, 0, 0, 0, 0, 0, 8, 0][..]).is_err());
    }
}
