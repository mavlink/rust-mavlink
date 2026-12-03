use std::fs::File;
use std::io::{self, Write};

use mavlink::dialects::all::MavMessage;
use mavlink::error::MessageReadError;
use mavlink::{MAVLinkMessageRaw, MavlinkReader};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: dump-accepted-frames-rust <mavlink-stream>")?;
    let mut reader = MavlinkReader::new(File::open(path)?);
    let mut out = io::BufWriter::new(io::stdout().lock());

    loop {
        let frame = match reader.read_any_raw_message::<MavMessage>() {
            Ok(frame) => frame,
            Err(MessageReadError::Io(err)) if err.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err.into()),
        };
        let bytes = match &frame {
            MAVLinkMessageRaw::V1(message) => message.raw_bytes(),
            MAVLinkMessageRaw::V2(message) => message.raw_bytes(),
        };
        for byte in bytes {
            write!(out, "{byte:02x}")?;
        }
        writeln!(out)?;
    }
    out.flush()?;
    Ok(())
}
