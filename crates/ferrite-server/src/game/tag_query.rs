//! Read-only block NBT queries, executed in the region owning the queried chunk.
use super::anvil::AnvilChunkSource;
use ferrite_net::game::{Outbound, packet};
use ferrite_protocol::{
    packets::play::{BlockEntityTagQuery, TagQueryResponse},
    types::BlockPos,
};

pub(super) fn block_entity(
    source: Option<&AnvilChunkSource>,
    query: &BlockEntityTagQuery,
) -> Outbound {
    let BlockPos { x, y, z } = BlockPos::unpack(query.location);
    let nbt = source.and_then(|source| {
        let mut data = source.block_entity(x, y, z)?.data;
        // Vanilla writes the contents without the save-format coordinates and type key.
        for key in ["x", "y", "z", "id"] {
            data.shift_remove(key);
        }
        Some(data)
    });
    packet(&TagQueryResponse {
        transaction: query.transaction,
        nbt,
    })
}
