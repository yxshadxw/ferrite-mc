use super::*;
use ferrite_nbt::{Compound, Tag, binary};

const MAX_TAG_BYTES: usize = crate::frame::MAX_FRAME_LEN - 16;

#[derive(Debug, Clone, PartialEq)]
pub struct BlockEntityTagQuery {
    pub transaction: VarInt,
    pub location: i64,
}

impl Encode for BlockEntityTagQuery {
    fn encode(&self, out: &mut Vec<u8>) {
        self.transaction.encode(out);
        self.location.encode(out);
    }
}

impl Decode for BlockEntityTagQuery {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let transaction = VarInt::decode(buf)?;
        let location = i64::decode(buf)?;
        if !buf.is_empty() {
            return Err(DecodeError::Invalid("trailing block entity query data"));
        }
        Ok(Self {
            transaction,
            location,
        })
    }
}

impl Packet for BlockEntityTagQuery {
    const ID: i32 = 2;
    const STATE: State = State::Play;
    const BOUND: Bound = Bound::Serverbound;
}

#[derive(Debug, Clone, PartialEq)]
pub struct TagQueryResponse {
    pub transaction: VarInt,
    pub nbt: Option<Compound>,
}

impl Encode for TagQueryResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        self.transaction.encode(out);
        if let Some(nbt) = &self.nbt
            && let Ok(encoded) = binary::write_network(&Tag::Compound(nbt.clone()))
            && encoded.len() <= MAX_TAG_BYTES
        {
            out.extend_from_slice(&encoded);
        } else {
            out.push(0);
        }
    }
}

impl Decode for TagQueryResponse {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let transaction = VarInt::decode(buf)?;
        let nbt = match *buf {
            [0] => None,
            bytes if bytes.len() <= MAX_TAG_BYTES => match binary::read_network(bytes) {
                Ok(Tag::Compound(nbt)) => Some(nbt),
                _ => return Err(DecodeError::Invalid("tag query NBT")),
            },
            _ => return Err(DecodeError::Invalid("tag query NBT length")),
        };
        *buf = &[];
        Ok(Self { transaction, nbt })
    }
}

impl Packet for TagQueryResponse {
    const ID: i32 = 126;
    const STATE: State = State::Play;
    const BOUND: Bound = Bound::Clientbound;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_roundtrip_rejects_truncated_and_trailing_data() {
        let query = BlockEntityTagQuery {
            transaction: VarInt(145),
            location: crate::types::BlockPos::new(-17, 64, 257).pack(),
        };
        let mut bytes = Vec::new();
        query.encode(&mut bytes);
        assert_eq!(
            BlockEntityTagQuery::decode(&mut bytes.as_slice()).unwrap(),
            query
        );
        assert!(BlockEntityTagQuery::decode(&mut &bytes[..bytes.len() - 1]).is_err());
        bytes.push(0);
        assert!(BlockEntityTagQuery::decode(&mut bytes.as_slice()).is_err());
    }

    #[test]
    fn reply_roundtrip_with_or_without_tag() {
        for nbt in [
            None,
            Some(Compound::from([("BurnTime".into(), Tag::Short(25))])),
        ] {
            let response = TagQueryResponse {
                transaction: VarInt(145),
                nbt,
            };
            let mut bytes = Vec::new();
            response.encode(&mut bytes);
            assert_eq!(
                TagQueryResponse::decode(&mut bytes.as_slice()).unwrap(),
                response
            );
            bytes.push(0);
            assert!(TagQueryResponse::decode(&mut bytes.as_slice()).is_err());
        }
    }

    #[test]
    fn oversized_tag_uses_an_empty_reply() {
        let mut bytes = Vec::new();
        TagQueryResponse {
            transaction: VarInt(1),
            nbt: Some(Compound::from([(
                "oversized".into(),
                Tag::ByteArray(vec![0; MAX_TAG_BYTES + 1]),
            )])),
        }
        .encode(&mut bytes);
        assert_eq!(bytes, [1, 0]);
    }
}
