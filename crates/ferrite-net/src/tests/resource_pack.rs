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

#[tokio::test]
async fn conduct_and_reconfiguration_use_the_same_connection() {
    use ferrite_protocol::packets::{
        configuration::{
            AcceptCodeOfConduct, AcknowledgeFinishConfiguration, CodeOfConduct,
            ConfigCookieRequest, ConfigCookieResponse, ConfigStoreCookie, ConfigTransfer,
        },
        play::{ConfigurationAcknowledged, StartConfiguration},
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let mut client = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (server, _) = listener.accept().await.unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let config = ServerConfig {
        online_mode: false,
        game: Some(tx),
        cookie_route: Some(Arc::new(CookieRoute {
            key: "test:route".into(),
            decide: |_, value| CookieDecision {
                store: Some(vec![42]),
                transfer: (value == Some(&[42][..])).then(|| ("localhost".into(), 25565)),
            },
        })),
        code_of_conduct: Arc::new([("en_us".into(), "rules".into())].into()),
        ..Default::default()
    };
    let task = tokio::spawn(configure(
        Wire::new(server),
        FrameDecoder::default(),
        FrameEncoder::default(),
        config,
        Profile {
            uuid: uuid::Uuid::new_v4(),
            name: "Rules".into(),
            properties: vec![],
            address: None,
            chat_visibility: 0,
        },
    ));
    let mut decoder = FrameDecoder::default();
    send_packet(&mut client, &LoginAcknowledged).await.unwrap();
    for round in 0..3 {
        let mut accepted = false;
        loop {
            let bytes = read_packet_timeout(&mut client, &mut decoder, Duration::from_secs(10))
                .await
                .unwrap();
            let mut b = bytes.as_slice();
            match VarInt::decode(&mut b).unwrap().0 {
                ClientboundKnownPacks::ID => send_packet(
                    &mut client,
                    &ServerboundKnownPacks {
                        packs: ClientboundKnownPacks::decode(&mut b).unwrap().packs,
                    },
                )
                .await
                .unwrap(),
                ConfigCookieRequest::ID => {
                    let request = ConfigCookieRequest::decode(&mut b).unwrap();
                    assert_eq!(request.key, "test:route");
                    send_packet(
                        &mut client,
                        &ConfigCookieResponse {
                            key: request.key,
                            payload: (round == 2).then(|| vec![42]),
                        },
                    )
                    .await
                    .unwrap();
                }
                ConfigStoreCookie::ID => {
                    assert_eq!(ConfigStoreCookie::decode(&mut b).unwrap().payload, [42])
                }
                ConfigTransfer::ID => {
                    assert_eq!(round, 2);
                    assert_eq!(ConfigTransfer::decode(&mut b).unwrap().port.0, 25565);
                    task.await.unwrap().unwrap();
                    return;
                }
                CodeOfConduct::ID => {
                    assert_eq!(CodeOfConduct::decode(&mut b).unwrap().text, "rules");
                    send_packet(&mut client, &AcceptCodeOfConduct)
                        .await
                        .unwrap();
                    accepted = true;
                }
                FinishConfiguration::ID => {
                    assert!(accepted);
                    send_packet(&mut client, &AcknowledgeFinishConfiguration)
                        .await
                        .unwrap();
                    break;
                }
                _ => {}
            }
        }
        let Some(game::GameMessage::Joined { outbound, .. }) = rx.recv().await else {
            panic!("missing play join")
        };
        if round < 2 {
            outbound.reconfigure().unwrap();
            let bytes = read_packet_timeout(&mut client, &mut decoder, Duration::from_secs(5))
                .await
                .unwrap();
            assert_eq!(bytes, [StartConfiguration::ID as u8]);
            send_packet(&mut client, &ConfigurationAcknowledged {})
                .await
                .unwrap();
            assert!(matches!(
                rx.recv().await,
                Some(game::GameMessage::Left { .. })
            ));
        }
    }
    panic!("expected a transfer");
}
