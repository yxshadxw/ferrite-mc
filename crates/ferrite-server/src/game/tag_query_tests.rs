use super::*;
use ferrite_nbt::{Compound, Tag};
use ferrite_protocol::packets::play::{BlockEntityTagQuery, TagQueryResponse};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn block_nbt_replies_to_operators_only() {
    use crate::game::commands_world::WorldBlocks;

    let (source, world, addr, server) = memory_world_for(1, "TagOp").await;
    let position = [1, 64, 0];
    source
        .set_block(
            position[0],
            position[1],
            position[2],
            block("command_block", &[]),
        )
        .unwrap();
    let data = Compound::from([
        ("id".into(), Tag::String("minecraft:command_block".into())),
        ("Command".into(), Tag::String("say query test".into())),
    ]);
    assert!(source.set_block_entity(position, &data));
    let query = BlockEntityTagQuery {
        transaction: VarInt(135),
        location: BlockPos::new(position[0], position[1], position[2]).pack(),
    };

    let mut operator = Bot::join(addr, "TagOp").await;
    operator.until(46).await;
    operator.send(&query).await;
    let reply = operator.until(TagQueryResponse::ID).await;
    let reply = TagQueryResponse::decode(&mut reply.as_slice()).unwrap();
    assert_eq!(reply.transaction, query.transaction);
    assert_eq!(
        reply.nbt,
        Some(Compound::from([(
            "Command".into(),
            Tag::String("say query test".into())
        )]))
    );

    operator
        .send(&BlockEntityTagQuery {
            transaction: VarInt(136),
            location: BlockPos::new(4, 64, 0).pack(),
        })
        .await;
    let empty = operator.until(TagQueryResponse::ID).await;
    let empty = TagQueryResponse::decode(&mut empty.as_slice()).unwrap();
    assert_eq!(empty.transaction, VarInt(136));
    assert_eq!(empty.nbt, None);

    let mut player = Bot::join(addr, "TagGuest").await;
    player.until(46).await;
    player.send(&query).await;
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(500),
            player.until(TagQueryResponse::ID),
        )
        .await
        .is_err()
    );

    drop(operator);
    drop(player);
    world.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn block_nbt_follows_the_target_chunk_owner() {
    use crate::game::commands_world::WorldBlocks;
    use ferrite_protocol::packets::play::ChunkData;

    let (source, world, addr, server) = memory_world_for(1, "TagOp").await;
    let mut operator = Bot::join(addr, "TagOp").await;
    operator.until(ChunkData::ID).await;
    let mut far_player = Bot::join(addr, "FarPlayer").await;
    far_player.until(ChunkData::ID).await;
    world
        .console_command("tp FarPlayer 600 65 0".into())
        .await
        .unwrap();
    loop {
        let body = far_player.until(ChunkData::ID).await;
        let mut header = body.as_slice();
        if (
            i32::decode(&mut header).unwrap(),
            i32::decode(&mut header).unwrap(),
        ) == (37, 0)
        {
            break;
        }
    }
    let data = Compound::from([
        ("id".into(), Tag::String("minecraft:command_block".into())),
        ("Command".into(), Tag::String("say distant region".into())),
    ]);
    assert!(source.set_block_entity([600, 64, 0], &data));
    operator
        .send(&BlockEntityTagQuery {
            transaction: VarInt(1),
            location: BlockPos::new(600, 64, 0).pack(),
        })
        .await;
    let response = operator.until(TagQueryResponse::ID).await;
    let response = TagQueryResponse::decode(&mut response.as_slice()).unwrap();
    assert_eq!(
        response.nbt.and_then(|mut tag| tag.shift_remove("Command")),
        Some(Tag::String("say distant region".into()))
    );
    drop(operator);
    drop(far_player);
    world.shutdown().await.unwrap();
    server.abort();
}
