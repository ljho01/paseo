//! Raw DEFLATE for the frames of a relay connection.

use crate::{NativePaseoCompressionEvents, NativePaseoCompressionSpec};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use rn_gpui_module::{ArrayBuffer, ModuleError};

pub struct PaseoCompression;

impl NativePaseoCompressionSpec for PaseoCompression {
    fn new(_events: NativePaseoCompressionEvents) -> Self {
        Self
    }

    async fn deflate_raw(&self, input: ArrayBuffer) -> Result<ArrayBuffer, ModuleError> {
        deflate(&input).map(ArrayBuffer)
    }

    async fn inflate_raw(
        &self,
        input: ArrayBuffer,
        max_output_bytes: f64,
    ) -> Result<ArrayBuffer, ModuleError> {
        inflate(&input, max_output_bytes as usize).map(ArrayBuffer)
    }
}

fn deflate(input: &[u8]) -> Result<Vec<u8>, ModuleError> {
    let mut stream = Compress::new(Compression::default(), false);
    let mut output = Vec::with_capacity(input.len() / 3 + 64);
    loop {
        let read = stream.total_in() as usize;
        let status = stream
            .compress_vec(&input[read..], &mut output, FlushCompress::Finish)
            .map_err(|error| ModuleError::new(error.to_string()))?;
        if status == Status::StreamEnd {
            return Ok(output);
        }
        output.reserve(output.capacity().max(1024));
    }
}

/// The output grows as it is written, so a small frame that would become a huge one costs no more
/// than the limit.
fn inflate(input: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, ModuleError> {
    if input.is_empty() {
        return Err(ModuleError::new("Empty deflate-raw payload"));
    }
    let invalid = || ModuleError::new("Invalid deflate-raw payload");
    // One more byte than allowed tells a full frame from one that goes on.
    let limit = max_output_bytes.saturating_add(1);
    let mut stream = Decompress::new(false);
    let mut output = Vec::with_capacity(
        (input.len().saturating_mul(4))
            .clamp(256, 1 << 20)
            .min(limit),
    );
    loop {
        let (read, written) = (stream.total_in(), output.len());
        let status = stream
            .decompress_vec(&input[read as usize..], &mut output, FlushDecompress::None)
            .map_err(|_| invalid())?;
        if output.len() > max_output_bytes {
            return Err(ModuleError::new(format!(
                "Decompressed frame exceeded limit ({max_output_bytes} bytes)"
            )));
        }
        if status == Status::StreamEnd {
            let ended_early = stream.total_in() < input.len() as u64;
            return if ended_early {
                Err(invalid())
            } else {
                Ok(output)
            };
        }
        if output.len() == output.capacity() {
            let room = output.capacity().max(256).min(limit - output.len());
            output.reserve_exact(room);
        } else if stream.total_in() == read && output.len() == written {
            // Room to write and nothing left to read: the end is missing.
            return Err(invalid());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(result: Result<Vec<u8>, ModuleError>) -> String {
        result.unwrap_err().message
    }

    #[test]
    fn frames_come_back_as_they_were() {
        let noise: Vec<u8> = (0..300_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        for frame in [
            Vec::new(),
            b"a".to_vec(),
            "{\"type\":\"한국어\"}".repeat(20_000).into_bytes(),
            noise,
        ] {
            let packed = deflate(&frame).unwrap();
            assert_eq!(inflate(&packed, frame.len()).unwrap(), frame);
        }
    }

    #[test]
    fn output_stops_at_the_limit() {
        let packed = deflate(&vec![0; 50_000_000]).unwrap();
        assert!(packed.len() < 100_000);
        assert_eq!(
            message(inflate(&packed, 1000)),
            "Decompressed frame exceeded limit (1000 bytes)"
        );
        assert_eq!(
            message(inflate(&packed, 49_999_999)),
            "Decompressed frame exceeded limit (49999999 bytes)"
        );
        assert_eq!(inflate(&packed, 50_000_000).unwrap().len(), 50_000_000);
    }

    #[test]
    fn bad_frames_are_refused() {
        let packed = deflate(b"some text that is compressed").unwrap();
        assert_eq!(message(inflate(&[], 10)), "Empty deflate-raw payload");
        for bad in [
            packed[..packed.len() - 1].to_vec(),
            [packed.clone(), vec![0]].concat(),
            vec![0xFF; 20],
        ] {
            assert_eq!(message(inflate(&bad, 1000)), "Invalid deflate-raw payload");
        }
    }
}
