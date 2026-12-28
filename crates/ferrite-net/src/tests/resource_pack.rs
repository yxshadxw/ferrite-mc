use super::*;
use ferrite_protocol::packets::{
    configuration::{
        ClientboundKnownPacks, ConfigurationDisconnect, FinishConfiguration, ResourcePackPush,
        ResourcePackResponse, ServerboundKnownPacks,
    },
    login::LoginAcknowledged,
};

#[tokio::test]
async fn resource_pack_decline_controls_configuration_exit() {
    for required in [false, true] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let mut client = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        let pack = ResourcePackPush {
            id: uuid::Uuid::new_v4(),
            url: "https://example.com/pack.zip".into(),
            hash: String::new(),
            required,
            prompt: None,
        };
        let config = ServerConfig {
            online_mode: false,
            resource_pack: Some(Arc::new(pack.clone())),
            read_timeout: Duration::from_secs(5),
            ..Default::default()
        };
        let task = tokio::spawn(configure(
            Wire::new(server),
            FrameDecoder::default(),
            FrameEncoder::default(),
            config,
            Profile {
                uuid: uuid::Uuid::new_v4(),
                name: "PackTester".into(),
                properties: Vec::new(),
                address: None,
                chat_visibility: 0,
            },
        ));
        let mut decoder = FrameDecoder::default();
        send_packet(&mut client, &LoginAcknowledged).await.unwrap();
        loop {
            let frame = read_packet(&mut client, &mut decoder).await.unwrap();
            let mut data = frame.as_slice();
            if VarInt::decode(&mut data).unwrap().0 == ClientboundKnownPacks::ID {
                let known = ClientboundKnownPacks::decode(&mut data).unwrap();
                send_packet(&mut client, &ServerboundKnownPacks { packs: known.packs })
                    .await
                    .unwrap();
                break;
            }
        }
        let frame = read_packet(&mut client, &mut decoder).await.unwrap();
        let mut data = frame.as_slice();
        assert_eq!(VarInt::decode(&mut data).unwrap().0, ResourcePackPush::ID);
        assert_eq!(ResourcePackPush::decode(&mut data).unwrap(), pack);
        send_packet(
            &mut client,
            &ResourcePackResponse {
                id: pack.id,
                action: VarInt(1),
            },
        )
        .await
        .unwrap();
        loop {
            let frame = read_packet(&mut client, &mut decoder).await.unwrap();
            let id = VarInt::decode(&mut frame.as_slice()).unwrap().0;
            if required {
                assert_eq!(id, ConfigurationDisconnect::ID);
                assert!(task.await.unwrap().is_err());
                break;
            }
            assert_ne!(id, ConfigurationDisconnect::ID);
            if id == FinishConfiguration::ID {
                task.abort();
                break;
            }
        }
    }
}
