pub mod test_shared;

#[cfg(feature = "dialect-common")]
fn noisy_stream() -> Vec<u8> {
    use test_shared::{HEARTBEAT_V1, HEARTBEAT_V2};

    let mut bad_crc = HEARTBEAT_V1.to_vec();
    *bad_crc.last_mut().unwrap() ^= 1;
    [&[0x12, 0x34], HEARTBEAT_V1, &bad_crc, HEARTBEAT_V2, &[0x56]].concat()
}

#[cfg(feature = "dialect-common")]
mod test_agnostic_encode_decode {
    use super::noisy_stream;
    use mavlink::{MAVLinkMessageRaw, dialects::common::MavMessage};
    use mavlink_core::MavlinkReader;
    use std::io::Write;

    #[test]
    pub fn test_read_heartbeats() {
        let mut buf = vec![];
        _ = buf.write(crate::test_shared::HEARTBEAT_V1);
        _ = buf.write(crate::test_shared::HEARTBEAT_V2);
        let mut r = MavlinkReader::new(buf.as_slice());
        // read 2 messages
        for _ in 0..2 {
            let (header, msg) = r.read_any_message().expect("Failed to parse message");

            assert_eq!(header, crate::test_shared::COMMON_MSG_HEADER);
            let heartbeat_msg = crate::test_shared::get_heartbeat_msg();

            if let mavlink::dialects::common::MavMessage::HEARTBEAT(msg) = msg {
                assert_eq!(msg.custom_mode, heartbeat_msg.custom_mode);
                assert_eq!(msg.mavtype, heartbeat_msg.mavtype);
                assert_eq!(msg.autopilot, heartbeat_msg.autopilot);
                assert_eq!(msg.base_mode, heartbeat_msg.base_mode);
                assert_eq!(msg.system_status, heartbeat_msg.system_status);
                assert_eq!(msg.mavlink_version, heartbeat_msg.mavlink_version);
            } else {
                panic!("Decoded wrong message type")
            }
        }
    }

    #[test]
    pub fn test_read_inbetween_garbage() {
        let buf = noisy_stream();
        let mut r = MavlinkReader::new(buf.as_slice());
        assert!(matches!(
            r.read_any_raw_message::<MavMessage>().unwrap(),
            MAVLinkMessageRaw::V1(_)
        ));
        assert!(matches!(
            r.read_any_raw_message::<MavMessage>().unwrap(),
            MAVLinkMessageRaw::V2(_)
        ));
        assert!(r.read_any_raw_message::<MavMessage>().is_err());
    }
}

#[cfg(all(feature = "std", feature = "tokio", feature = "dialect-common"))]
mod test_agnostic_encode_decode_async {
    use super::noisy_stream;
    use mavlink::{MAVLinkMessageRaw, dialects::common::MavMessage};
    use mavlink_core::AsyncMavlinkReader;
    use std::io::Write;

    #[tokio::test]
    pub async fn test_read_heartbeats() {
        let mut buf = vec![];
        _ = buf.write(crate::test_shared::HEARTBEAT_V1);
        _ = buf.write(crate::test_shared::HEARTBEAT_V2);
        let mut r = AsyncMavlinkReader::new(buf.as_slice());
        // read 2 messages
        for _ in 0..2 {
            let (header, msg) = r.read_any_message().await.expect("Failed to parse message");

            assert_eq!(header, crate::test_shared::COMMON_MSG_HEADER);
            let heartbeat_msg = crate::test_shared::get_heartbeat_msg();

            if let mavlink::dialects::common::MavMessage::HEARTBEAT(msg) = msg {
                assert_eq!(msg.custom_mode, heartbeat_msg.custom_mode);
                assert_eq!(msg.mavtype, heartbeat_msg.mavtype);
                assert_eq!(msg.autopilot, heartbeat_msg.autopilot);
                assert_eq!(msg.base_mode, heartbeat_msg.base_mode);
                assert_eq!(msg.system_status, heartbeat_msg.system_status);
                assert_eq!(msg.mavlink_version, heartbeat_msg.mavlink_version);
            } else {
                panic!("Decoded wrong message type")
            }
        }
    }

    #[tokio::test]
    pub async fn test_read_inbetween_garbage() {
        let buf = noisy_stream();
        let mut r = AsyncMavlinkReader::new(buf.as_slice());
        assert!(matches!(
            r.read_any_raw_message::<MavMessage>().await.unwrap(),
            MAVLinkMessageRaw::V1(_)
        ));
        assert!(matches!(
            r.read_any_raw_message::<MavMessage>().await.unwrap(),
            MAVLinkMessageRaw::V2(_)
        ));
        assert!(r.read_any_raw_message::<MavMessage>().await.is_err());
    }
}
