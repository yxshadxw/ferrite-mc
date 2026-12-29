use super::*;

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct StatEntry {
    pub category: i32,
    pub id: i32,
    pub value: i32,
}
#[derive(Debug, PartialEq, Clone)]
pub struct AwardStats(pub Vec<StatEntry>);
impl Packet for AwardStats {
    const ID: i32 = 3;
    const STATE: State = State::Play;
    const BOUND: Bound = Bound::Clientbound;
}
impl Encode for AwardStats {
    fn encode(&self, out: &mut Vec<u8>) {
        VarInt(self.0.len() as i32).encode(out);
        for entry in &self.0 {
            for value in [entry.category, entry.id, entry.value] {
                VarInt(value).encode(out);
            }
        }
    }
}
impl Decode for AwardStats {
    fn decode(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let count = VarInt::decode(buf)?.0 as usize;
        if count > buf.len() / 3 || count > 65536 {
            return Err(DecodeError::Invalid("statistics count"));
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let category = VarInt::decode(buf)?.0;
            let id = VarInt::decode(buf)?.0;
            if !(0..9).contains(&category) || id < 0 {
                return Err(DecodeError::Invalid("statistic key"));
            }
            entries.push(StatEntry {
                category,
                id,
                value: VarInt::decode(buf)?.0,
            });
        }
        Ok(Self(entries))
    }
}
#[test]
fn all_categories_and_invalid_stats() {
    let msg = AwardStats(
        (0..9)
            .map(|category| StatEntry {
                category,
                id: 150,
                value: 123456,
            })
            .collect(),
    );
    let mut buf = Vec::new();
    msg.encode(&mut buf);
    assert_eq!(AwardStats::decode(&mut buf.as_slice()).unwrap(), msg);
    assert!(AwardStats::decode(&mut &buf[..buf.len() - 1]).is_err());
    assert!(AwardStats::decode(&mut &[1, 9, 0, 0][..]).is_err());
    assert!(AwardStats::decode(&mut &[127][..]).is_err());
}
