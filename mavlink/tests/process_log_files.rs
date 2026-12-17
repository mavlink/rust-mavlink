#[cfg(all(feature = "default", feature = "dialect-ardupilotmega"))]
mod test_shared;

#[cfg(all(feature = "default", feature = "dialect-ardupilotmega"))]
mod process_files {
    use crate::test_shared::{LOG_FRAME_COUNT, RAW_LOG_PATH};
    use mavlink::MavConnection;
    use mavlink::dialects::ardupilotmega::MavMessage;
    use mavlink::error::MessageReadError;

    #[test]
    pub fn get_file() {
        let filename = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(RAW_LOG_PATH)
            .canonicalize()
            .unwrap();
        let filename = filename.to_str().unwrap();
        dbg!(filename);

        println!("Processing file: {filename}");
        let connection_string = format!("file:{filename}");

        // Process file
        process_file(&connection_string);
    }

    pub fn process_file(connection_string: &str) {
        let vehicle = mavlink::connect::<MavMessage>(connection_string);
        assert!(vehicle.is_ok(), "Incomplete address should error");

        let vehicle = vehicle.unwrap();
        let mut counter = 0;
        loop {
            match vehicle.recv() {
                Ok((_header, _msg)) => {
                    counter += 1;
                }
                Err(MessageReadError::Io(e)) => {
                    if e.kind() == std::io::ErrorKind::WouldBlock {
                        continue;
                    } else {
                        println!("recv error: {e:?}");
                        break;
                    }
                }
                _ => {}
            }
        }

        println!("Number of parsed messages: {counter}");
        assert_eq!(counter, LOG_FRAME_COUNT);
    }
}
