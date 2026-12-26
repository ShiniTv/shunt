#![forbid(unsafe_code)]

//! Binary framing protocol for Shunt's 3 independent logical streams (Video, Audio, Control).

pub const HEADER_SIZE: usize = 14;
pub const FLAG_KEYFRAME: u8 = 0b0000_0001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StreamKind {
    Video = 1,
    Audio = 2,
    Control = 3,
}

impl TryFrom<u8> for StreamKind {
    type Error = FrameError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Video),
            2 => Ok(Self::Audio),
            3 => Ok(Self::Control),
            other => Err(FrameError::UnknownStreamKind(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub kind: StreamKind,
    pub flags: u8,
    pub pts_us: u64,
    pub payload_len: u32,
}

impl FrameHeader {
    pub fn encode(self) -> [u8; HEADER_SIZE] {
        let mut buf = [0u8; HEADER_SIZE];
        buf[0] = self.kind as u8;
        buf[1] = self.flags;
        buf[2..10].copy_from_slice(&self.pts_us.to_be_bytes());
        buf[10..14].copy_from_slice(&self.payload_len.to_be_bytes());
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() < HEADER_SIZE {
            return Err(FrameError::TruncatedHeader);
        }
        let kind = StreamKind::try_from(bytes[0])?;
        let flags = bytes[1];
        let pts_us = u64::from_be_bytes(bytes[2..10].try_into().expect("slice length checked"));
        let payload_len =
            u32::from_be_bytes(bytes[10..14].try_into().expect("slice length checked"));
        Ok(Self {
            kind,
            flags,
            pts_us,
            payload_len,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    TruncatedHeader,
    UnknownStreamKind(u8),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_frame_header() {
        let original = FrameHeader {
            kind: StreamKind::Video,
            flags: FLAG_KEYFRAME,
            pts_us: 12_345_678,
            payload_len: 128_000,
        };
        let encoded = original.encode();
        let decoded = FrameHeader::decode(&encoded).expect("valid header");
        assert_eq!(decoded, original);
    }

    #[test]
    fn rejects_unknown_stream_kind() {
        let mut bad = FrameHeader {
            kind: StreamKind::Control,
            flags: 0,
            pts_us: 0,
            payload_len: 4,
        }
        .encode();
        bad[0] = 99;
        assert_eq!(
            FrameHeader::decode(&bad),
            Err(FrameError::UnknownStreamKind(99))
        );
    }
}
