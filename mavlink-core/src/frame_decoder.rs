//! Incremental MAVLink frame boundary detection.

use crate::{Dialect, MAV_STX, MAV_STX_V2, MavlinkVersion, calculate_crc, consts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VersionFilter {
    Exact(MavlinkVersion),
    Any,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameMeta {
    pub(crate) version: MavlinkVersion,
    pub(crate) len: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameRef<'a> {
    bytes: &'a [u8],
    version: MavlinkVersion,
}

impl<'a> FrameRef<'a> {
    #[inline]
    pub(crate) fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    #[inline]
    pub(crate) fn version(self) -> MavlinkVersion {
        self.version
    }

    #[inline]
    pub(crate) fn message_id(self) -> u32 {
        match self.version {
            MavlinkVersion::V1 => u32::from(self.bytes[5]),
            MavlinkVersion::V2 if self.has_32bit_sysid() => {
                u32::from_le_bytes([self.bytes[10], self.bytes[11], self.bytes[12], 0])
            }
            MavlinkVersion::V2 => {
                u32::from_le_bytes([self.bytes[7], self.bytes[8], self.bytes[9], 0])
            }
        }
    }

    #[inline]
    pub(crate) fn sequence(self) -> u8 {
        match self.version {
            MavlinkVersion::V1 => self.bytes[2],
            MavlinkVersion::V2 => self.bytes[4],
        }
    }

    #[inline]
    pub(crate) fn system_id(self) -> u32 {
        match self.version {
            MavlinkVersion::V1 => self.bytes[3] as u32,
            MavlinkVersion::V2 if self.has_32bit_sysid() => {
                u32::from_le_bytes(self.bytes[5..=8].try_into().unwrap())
            }
            MavlinkVersion::V2 => self.bytes[5] as u32,
        }
    }

    #[inline]
    pub(crate) fn component_id(self) -> u8 {
        match self.version {
            MavlinkVersion::V1 => self.bytes[4],
            MavlinkVersion::V2 if self.has_32bit_sysid() => {
                self.bytes[6 + consts::v2::SYSID32_EXTRA_HEADER_SIZE]
            }
            MavlinkVersion::V2 => self.bytes[6],
        }
    }

    #[inline]
    pub(crate) fn payload(self) -> &'a [u8] {
        let start = match self.version {
            MavlinkVersion::V1 => consts::STX_SIZE + consts::v1::HEADER_SIZE,
            MavlinkVersion::V2 => {
                let mut extra_header_size = 0;
                if self.has_32bit_sysid() {
                    extra_header_size += consts::v2::SYSID32_EXTRA_HEADER_SIZE;
                }
                if self.has_32bit_target() {
                    extra_header_size += consts::v2::TARGET32_EXTRA_HEADER_SIZE;
                }
                consts::STX_SIZE + consts::v2::MIN_HEADER_SIZE + extra_header_size
            }
        };
        &self.bytes[start..start + usize::from(self.bytes[consts::PAYLOAD_LEN_OFFSET])]
    }

    #[inline]
    fn has_32bit_sysid(self) -> bool {
        self.bytes[consts::v2::INCOMPAT_FLAGS_OFFSET] & consts::v2::IFLAG_SYSID32 != 0
    }

    #[inline]
    fn has_32bit_target(self) -> bool {
        self.bytes[consts::v2::INCOMPAT_FLAGS_OFFSET] & consts::v2::IFLAG_TARGET32 != 0
    }
}

/// Decoder shared by blocking and asynchronous readers.
///
/// The buffer can hold at least one maximum-size MAVLink frame. Input may
/// arrive in arbitrary chunks; complete trailing frames remain buffered for
/// the next call. Rejected candidates are skipped up to their declared end.
pub(crate) struct FrameDecoder {
    #[cfg(feature = "std")]
    buffer: Box<[u8]>,
    #[cfg(not(feature = "std"))]
    buffer: [u8; consts::MAX_FRAME_SIZE],
    start: usize,
    end: usize,
}

impl FrameDecoder {
    #[cfg(feature = "std")]
    pub(crate) fn new() -> Self {
        Self::with_capacity(consts::DEFAULT_READ_BUFFER_CAPACITY)
    }

    #[cfg(not(feature = "std"))]
    pub(crate) const fn new() -> Self {
        Self {
            buffer: [0; consts::MAX_FRAME_SIZE],
            start: 0,
            end: 0,
        }
    }

    #[cfg(feature = "std")]
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            buffer: vec![0; capacity.max(consts::MAX_FRAME_SIZE)].into_boxed_slice(),
            start: 0,
            end: 0,
        }
    }

    /// Returns the largest contiguous destination available for read-ahead.
    #[inline]
    pub(crate) fn spare_capacity_mut(&mut self) -> &mut [u8] {
        self.compact();
        &mut self.buffer[self.end..]
    }

    #[inline]
    pub(crate) fn commit(&mut self, count: usize) {
        assert!(count <= self.buffer.len() - self.end);
        self.end += count;
    }

    #[inline]
    pub(crate) fn next_frame<D: Dialect>(
        &mut self,
        filter: VersionFilter,
        dialect: &D,
    ) -> Option<FrameMeta> {
        loop {
            self.seek_marker()?;

            let version = marker_version(self.buffer[self.start])?;
            let candidate = &self.buffer[self.start..self.end];
            let header_prefix = match version {
                MavlinkVersion::V1 => 2,
                MavlinkVersion::V2 => 3,
            };
            if candidate.len() < header_prefix {
                return None;
            }

            let payload_len = usize::from(candidate[consts::PAYLOAD_LEN_OFFSET]);
            let incompat_flags = match version {
                MavlinkVersion::V1 => 0,
                MavlinkVersion::V2 => candidate[consts::v2::INCOMPAT_FLAGS_OFFSET],
            };
            let signature_len = if incompat_flags & consts::v2::IFLAG_SIGNED != 0 {
                consts::v2::SIGNATURE_SIZE
            } else {
                0
            };
            let is_32bit_sysid = incompat_flags & consts::v2::IFLAG_SYSID32 != 0;
            let header_len = match version {
                MavlinkVersion::V1 => consts::v1::HEADER_SIZE,
                MavlinkVersion::V2 => {
                    // depending on the incompatebility flags set the header can be up to 7 bytes longer,
                    // 3 bytes for 32 bit (source) system ids and 4 bytes for a 32 bit target system field
                    let mut extra_header_size = 0;
                    if is_32bit_sysid {
                        extra_header_size += consts::v2::SYSID32_EXTRA_HEADER_SIZE;
                    }
                    if candidate[consts::v2::INCOMPAT_FLAGS_OFFSET] & consts::v2::IFLAG_TARGET32
                        != 0
                    {
                        extra_header_size += consts::v2::TARGET32_EXTRA_HEADER_SIZE;
                    }
                    consts::v2::MIN_HEADER_SIZE + extra_header_size
                }
            };
            let checksum_offset = consts::STX_SIZE + header_len + payload_len;
            let frame_len = checksum_offset + consts::CHECKSUM_SIZE + signature_len;
            if candidate.len() < frame_len {
                return None;
            }
            let meta = FrameMeta {
                version,
                len: frame_len,
            };
            if matches!(filter, VersionFilter::Exact(required) if version != required)
                || incompat_flags & !consts::v2::SUPPORTED_IFLAGS != 0
            {
                self.advance(meta);
                continue;
            }

            let expected =
                u16::from_le_bytes([candidate[checksum_offset], candidate[checksum_offset + 1]]);
            let message_id = match version {
                MavlinkVersion::V1 => u32::from(candidate[5]),
                MavlinkVersion::V2 if is_32bit_sysid => {
                    u32::from_le_bytes([candidate[10], candidate[11], candidate[12], 0])
                }
                MavlinkVersion::V2 => {
                    u32::from_le_bytes([candidate[7], candidate[8], candidate[9], 0])
                }
            };
            let Some(extra_crc) = dialect.extra_crc(message_id) else {
                self.advance(meta);
                continue;
            };
            let actual = calculate_crc(&candidate[consts::STX_SIZE..checksum_offset], extra_crc);

            if actual == expected {
                return Some(meta);
            }

            self.advance(meta);
        }
    }

    #[inline]
    pub(crate) fn frame(&self, meta: FrameMeta) -> FrameRef<'_> {
        FrameRef {
            bytes: &self.buffer[self.start..self.start + meta.len],
            version: meta.version,
        }
    }

    #[inline]
    pub(crate) fn advance(&mut self, meta: FrameMeta) {
        self.start += meta.len;
        if self.start == self.end {
            self.start = 0;
            self.end = 0;
        }
    }

    fn seek_marker(&mut self) -> Option<()> {
        let offset = find_marker(&self.buffer[self.start..self.end]);
        match offset {
            Some(offset) => {
                self.start += offset;
                Some(())
            }
            None => {
                self.start = 0;
                self.end = 0;
                None
            }
        }
    }

    fn compact(&mut self) {
        if self.start == 0 {
            return;
        }
        self.buffer.copy_within(self.start..self.end, 0);
        self.end -= self.start;
        self.start = 0;
    }
}

#[inline]
fn find_marker(bytes: &[u8]) -> Option<usize> {
    let (&first, tail) = bytes.split_first()?;

    // A synchronized stream starts at a marker. Keep that path free of
    // search setup while retaining SIMD-accelerated bulk resynchronization.
    if matches!(first, MAV_STX | MAV_STX_V2) {
        return Some(0);
    }
    #[cfg(feature = "std")]
    let offset = memchr::memchr2(MAV_STX, MAV_STX_V2, tail);
    #[cfg(not(feature = "std"))]
    let offset = tail
        .iter()
        .position(|&byte| matches!(byte, MAV_STX | MAV_STX_V2));
    offset.map(|offset| offset + 1)
}

const fn marker_version(marker: u8) -> Option<MavlinkVersion> {
    match marker {
        MAV_STX => Some(MavlinkVersion::V1),
        MAV_STX_V2 => Some(MavlinkVersion::V2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::{Message, static_dialect::StaticDialect};

    struct TestMessage;

    impl Message for TestMessage {
        fn message_id(&self) -> u32 {
            0
        }
        fn message_name(&self) -> &'static str {
            "TEST"
        }
        fn target_system_id(&self) -> Option<u8> {
            None
        }
        fn target_component_id(&self) -> Option<u8> {
            None
        }
        fn target_system_id_mut(&mut self) -> Option<&mut u8> {
            None
        }
        fn target_component_id_mut(&mut self) -> Option<&mut u8> {
            None
        }
        fn ser(&self, _: crate::MavlinkVersion, _: &mut [u8]) -> usize {
            0
        }
        fn parse(
            _: crate::MavlinkVersion,
            _: u32,
            _: &[u8],
        ) -> Result<Self, crate::error::ParserError> {
            Ok(Self)
        }
        fn message_id_from_name(_: &str) -> Option<u32> {
            None
        }
        fn default_message_from_id(_: u32) -> Option<Self> {
            None
        }

        #[cfg(feature = "arbitrary")]
        fn random_message_from_id<R: rand::TryRng<Error = core::convert::Infallible>>(
            _: u32,
            _: &mut R,
        ) -> Option<Self> {
            None
        }

        fn extra_crc(_: u32) -> u8 {
            77
        }
    }

    fn test_frame(header: &[u8], payload: &[u8]) -> std::vec::Vec<u8> {
        let mut frame = header.to_vec();
        frame[consts::PAYLOAD_LEN_OFFSET] = payload.len() as u8;
        frame.extend_from_slice(payload);
        let crc = calculate_crc(&frame[1..], TestMessage::extra_crc(0));
        frame.extend_from_slice(&crc.to_le_bytes());
        frame
    }

    fn v2_frame(payload: &[u8]) -> std::vec::Vec<u8> {
        test_frame(&[MAV_STX_V2, 0, 0, 0, 1, 2, 3, 0, 0, 0], payload)
    }

    fn v2_frame_iflags(payload: &[u8], iflags: u8) -> std::vec::Vec<u8> {
        let mut frame = std::vec![MAV_STX_V2, payload.len() as u8, iflags, 0, 1, 2];
        if iflags & consts::v2::IFLAG_SYSID32 != 0 {
            frame.extend_from_slice(&[0; 3]);
        }
        frame.extend_from_slice(&[3, 0, 0, 0]);
        if iflags & consts::v2::IFLAG_TARGET32 != 0 {
            frame.extend_from_slice(&[0; 4]);
        }
        frame.extend_from_slice(payload);
        let crc = calculate_crc(&frame[1..], TestMessage::extra_crc(0));
        frame.extend_from_slice(&crc.to_le_bytes());
        frame
    }

    #[test]
    fn decodes_fragmented_and_adjacent_frames() {
        let first = v2_frame(&[1, 2, 3]);
        let second = v2_frame(&[4, 5]);
        let mut input = std::vec![9, 8, 7];
        input.extend_from_slice(&first);
        input.extend_from_slice(&second);

        for chunk_size in 1..=input.len() {
            let mut decoder = FrameDecoder::new();
            let mut offset = 0;
            let mut payloads = std::vec::Vec::new();
            while offset < input.len() {
                let amount = chunk_size
                    .min(input.len() - offset)
                    .min(decoder.spare_capacity_mut().len());
                decoder.spare_capacity_mut()[..amount]
                    .copy_from_slice(&input[offset..offset + amount]);
                decoder.commit(amount);
                offset += amount;

                while let Some(meta) =
                    decoder.next_frame(VersionFilter::Any, &StaticDialect::<TestMessage>::new())
                {
                    payloads.push(decoder.frame(meta).payload().to_vec());
                    decoder.advance(meta);
                }
            }
            assert_eq!(payloads, std::vec![std::vec![1, 2, 3], std::vec![4, 5]]);
        }
    }

    #[test]
    fn skips_embedded_frames_in_rejected_candidates() {
        let v1_frame = |payload: &[u8]| test_frame(&[MAV_STX, 0, 1, 2, 3, 0], payload);
        let bad_crc = |mut frame: std::vec::Vec<u8>| {
            *frame.last_mut().unwrap() ^= 1;
            frame
        };
        let nested_v2 = v2_frame(&[42]);
        // A one-byte short skip must not resume at either trailer marker.
        let mut rejected_v2 = v2_frame(&nested_v2);
        let checksum_offset = rejected_v2.len() - consts::CHECKSUM_SIZE;
        rejected_v2[checksum_offset] ^= 1;
        *rejected_v2.last_mut().unwrap() = MAV_STX_V2;

        let flags = 0x80 | consts::v2::IFLAG_SIGNED;
        let mut rejected_signed =
            test_frame(&[MAV_STX_V2, 0, flags, 0, 1, 2, 3, 0, 0, 0], &nested_v2);
        rejected_signed.extend_from_slice(&[0; consts::v2::SIGNATURE_SIZE]);
        *rejected_signed.last_mut().unwrap() = MAV_STX_V2;

        let dialect = StaticDialect::<TestMessage>::new();
        for (filter, mut input, next) in [
            (
                VersionFilter::Any,
                bad_crc(v1_frame(&v1_frame(&[42]))),
                v1_frame(&[43]),
            ),
            (VersionFilter::Any, rejected_v2, v2_frame(&[43])),
            (VersionFilter::Any, rejected_signed, v2_frame(&[43])),
            (
                VersionFilter::Exact(MavlinkVersion::V2),
                v1_frame(&nested_v2),
                v2_frame(&[43]),
            ),
        ] {
            let rejected_len = input.len();
            input.extend_from_slice(&next);
            for split in 0..=rejected_len {
                let mut decoder = FrameDecoder::new();
                decoder.spare_capacity_mut()[..split].copy_from_slice(&input[..split]);
                decoder.commit(split);
                assert!(decoder.next_frame(filter, &dialect).is_none());

                let tail = &input[split..];
                decoder.spare_capacity_mut()[..tail.len()].copy_from_slice(tail);
                decoder.commit(tail.len());
                let meta = decoder
                    .next_frame(filter, &dialect)
                    .expect("following frame");
                assert_eq!(decoder.frame(meta).bytes(), next.as_slice());
            }
        }
    }

    #[test]
    fn maximum_signed_frame_always_makes_progress() {
        use consts::{MAX_PAYLOAD_LEN, v2};

        for iflags in [
            0,
            v2::IFLAG_SYSID32,
            v2::IFLAG_TARGET32,
            v2::IFLAG_SYSID32 | v2::IFLAG_TARGET32,
        ] {
            let mut frame = v2_frame_iflags(&[0; MAX_PAYLOAD_LEN], iflags | v2::IFLAG_SIGNED);
            let extra_len = match iflags {
                0 => 0,
                v2::IFLAG_SYSID32 => v2::SYSID32_EXTRA_HEADER_SIZE,
                v2::IFLAG_TARGET32 => v2::TARGET32_EXTRA_HEADER_SIZE,
                6 => v2::SYSID32_EXTRA_HEADER_SIZE + v2::TARGET32_EXTRA_HEADER_SIZE,
                _ => unreachable!(),
            };

            frame.extend_from_slice(&[0; consts::v2::SIGNATURE_SIZE]);
            assert_eq!(
                frame.len(),
                consts::MAX_FRAME_SIZE
                    - consts::v2::SYSID32_EXTRA_HEADER_SIZE
                    - consts::v2::TARGET32_EXTRA_HEADER_SIZE
                    + extra_len
            );

            let mut decoder = FrameDecoder::new();
            decoder.spare_capacity_mut()[..frame.len()].copy_from_slice(&frame);
            decoder.commit(frame.len());
            let meta = decoder
                .next_frame(VersionFilter::Any, &StaticDialect::<TestMessage>::new())
                .expect("maximum frame");
            assert_eq!(
                meta.len,
                consts::MAX_FRAME_SIZE
                    - consts::v2::SYSID32_EXTRA_HEADER_SIZE
                    - consts::v2::TARGET32_EXTRA_HEADER_SIZE
                    + extra_len
            );
        }
    }

    #[test]
    fn marker_search_finds_either_version() {
        assert_eq!(find_marker(&[0, MAV_STX_V2, MAV_STX]), Some(1));

        for len in 0..=consts::MAX_FRAME_SIZE {
            let mut bytes = std::vec![0; len];
            assert_eq!(find_marker(&bytes), None);

            for position in 0..len {
                for marker in [MAV_STX, MAV_STX_V2] {
                    bytes[position] = marker;
                    assert_eq!(find_marker(&bytes), Some(position));
                    bytes[position] = 0;
                }
            }
        }
    }
}
