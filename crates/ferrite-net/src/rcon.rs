//! The Source RCON packet layout, apart from the sockets the server reads it from.

/// The request id, kind and body of a packet without its length: the body ends with two NULs.
pub fn parse_payload(payload: &[u8]) -> Option<(i32, i32, String)> {
    let (req_id, rest) = payload.split_first_chunk()?;
    let (kind, rest) = rest.split_first_chunk()?;
    let body = &rest[..rest.len().checked_sub(2)?];
    Some((
        i32::from_le_bytes(*req_id),
        i32::from_le_bytes(*kind),
        String::from_utf8_lossy(body).into_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payload_is_split_and_a_short_one_is_refused() {
        let mut payload = [7i32.to_le_bytes(), 2i32.to_le_bytes()].concat();
        payload.extend(b"list\0\0");
        assert_eq!(parse_payload(&payload), Some((7, 2, "list".into())));
        for len in 0..10 {
            assert_eq!(parse_payload(&payload[..len]), None, "{len}");
        }
        assert_eq!(parse_payload(&payload[..10]).unwrap().2, "");
    }
}
