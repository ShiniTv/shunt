//! Stateful Annex-B H.264 NAL unit splitter so Media Foundation never receives cut NAL units.

/// Buffers arbitrary byte chunks from a stream and yields complete Annex-B NAL units
/// (each prefixed with its start code `00 00 00 01` or `00 00 01`).
#[derive(Debug, Default)]
pub struct AnnexBSplitter {
    buf: Vec<u8>,
}

impl AnnexBSplitter {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(256 * 1024),
        }
    }

    /// Appends raw bytes and returns all complete NAL units discovered so far.
    /// Incomplete trailing bytes remain buffered until the next start code arrives.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(chunk);
        let mut units = Vec::new();

        // Find the first start code and drop any garbage bytes before it.
        let Some(first_start) = find_start_code(&self.buf, 0) else {
            // Keep at most the last 3 bytes in case a start code straddles chunks.
            if self.buf.len() > 3 {
                let keep_from = self.buf.len() - 3;
                self.buf.drain(..keep_from);
            }
            return units;
        };
        if first_start > 0 {
            self.buf.drain(..first_start);
        }

        // Extract every NAL unit delimited by a subsequent start code.
        let mut unit_start = 0usize;
        loop {
            let sc_len = start_code_len(&self.buf, unit_start);
            let search_from = unit_start + sc_len;
            match find_start_code(&self.buf, search_from) {
                Some(next_start) => {
                    if next_start > unit_start {
                        units.push(self.buf[unit_start..next_start].to_vec());
                    }
                    unit_start = next_start;
                }
                None => break,
            }
        }

        if unit_start > 0 {
            self.buf.drain(..unit_start);
        }

        units
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

/// Returns the H.264 `nal_unit_type` (low 5 bits of the first byte after start code).
pub fn nal_unit_type(nal: &[u8]) -> Option<u8> {
    let sc_len = start_code_len(nal, 0);
    if sc_len == 0 || nal.len() <= sc_len {
        return None;
    }
    Some(nal[sc_len] & 0x1F)
}

fn start_code_len(data: &[u8], pos: usize) -> usize {
    if pos + 4 <= data.len()
        && data[pos] == 0
        && data[pos + 1] == 0
        && data[pos + 2] == 0
        && data[pos + 3] == 1
    {
        4
    } else if pos + 3 <= data.len() && data[pos] == 0 && data[pos + 1] == 0 && data[pos + 2] == 1 {
        3
    } else {
        0
    }
}

fn find_start_code(data: &[u8], from: usize) -> Option<usize> {
    if data.len() < from + 3 {
        return None;
    }
    let mut i = from;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                // Prefer 4-byte start code if preceded by an extra 0x00 inside search range.
                if i > from && data[i - 1] == 0 {
                    return Some(i - 1);
                }
                return Some(i);
            }
            if i + 4 <= data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reassembles_nal_units_split_across_chunks() {
        let mut s = AnnexBSplitter::new();
        let stream = [
            0x00, 0x00, 0x00, 0x01, 0x67, 0x64, 0x00, 0x29, // SPS
            0x00, 0x00, 0x00, 0x01, 0x68, 0xEA, 0x43, 0xCB, // PPS
            0x00, 0x00, 0x01, 0x65, 0xAA, 0xBB,             // IDR
            0x00, 0x00, 0x00, 0x01, 0x41, 0x11,             // next slice delimiter
        ];

        // Split right in the middle of the PPS start code / payload.
        let mut out = s.push(&stream[..11]);
        out.extend(s.push(&stream[11..]));

        assert_eq!(out.len(), 3);
        assert_eq!(nal_unit_type(&out[0]), Some(7)); // SPS
        assert_eq!(nal_unit_type(&out[1]), Some(8)); // PPS
        assert_eq!(nal_unit_type(&out[2]), Some(5)); // IDR
    }

    #[test]
    fn ignores_leading_garbage_before_first_start_code() {
        let mut s = AnnexBSplitter::new();
        let out = s.push(&[0xFF, 0xEE, 0x00, 0x00, 0x00, 0x01, 0x67, 0x01, 0x00, 0x00, 0x01, 0x68]);
        assert_eq!(out.len(), 1);
        assert_eq!(nal_unit_type(&out[0]), Some(7));
    }
}
