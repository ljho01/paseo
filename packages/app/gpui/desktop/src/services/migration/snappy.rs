//! Snappy's block format (`format_description.txt`), decompression only.

/// Far above the blocks of a LevelDB table, so a damaged length cannot claim all memory.
const LARGEST: usize = 64 * 1024 * 1024;

pub fn decompress(mut input: &[u8]) -> Option<Vec<u8>> {
    let length = length(&mut input).filter(|length| *length <= LARGEST)?;
    let mut output = Vec::with_capacity(length);
    while let Some((&tag, rest)) = input.split_first() {
        input = rest;
        let high = usize::from(tag >> 2);
        let (offset, copied) = match tag & 3 {
            0 => {
                let literal = match high {
                    0..60 => high,
                    _ => little_endian(&mut input, high - 59)?,
                };
                output.extend_from_slice(take(&mut input, literal + 1)?);
                continue;
            }
            1 => {
                let low = little_endian(&mut input, 1)?;
                ((high >> 3) << 8 | low, (high & 7) + 4)
            }
            kind => {
                let bytes = if kind == 2 { 2 } else { 4 };
                (little_endian(&mut input, bytes)?, high + 1)
            }
        };
        let start = output.len().checked_sub(offset).filter(|_| offset > 0)?;
        // A copy may reach into what it writes itself.
        for index in start..start + copied {
            output.push(output[index]);
        }
    }
    (output.len() == length).then_some(output)
}

fn length(input: &mut &[u8]) -> Option<usize> {
    let mut length = 0;
    for shift in (0..35).step_by(7) {
        let byte = little_endian(input, 1)?;
        length |= (byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(length);
        }
    }
    None
}

fn take<'a>(input: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (taken, rest) = input.split_at_checked(length)?;
    *input = rest;
    Some(taken)
}

fn little_endian(input: &mut &[u8], bytes: usize) -> Option<usize> {
    let bytes = take(input, bytes)?.iter().rev();
    Some(bytes.fold(0, |value, byte| value << 8 | usize::from(*byte)))
}

#[cfg(test)]
mod tests {
    use super::decompress;

    #[test]
    fn literals_and_copies_of_every_size() {
        assert_eq!(decompress(b"\x05\x10hello").unwrap(), b"hello");
        // "ab", then ten bytes from two back, which overlap what they write.
        assert_eq!(
            decompress(b"\x0c\x04ab\x26\x02\x00").unwrap(),
            b"abababababab"
        );
        // A copy with a one-byte offset, and one with four bytes.
        assert_eq!(decompress(b"\x08\x0cabcd\x01\x04").unwrap(), b"abcdabcd");
        let four = b"\x08\x0cabcd\x0f\x04\x00\x00\x00";
        assert_eq!(decompress(four).unwrap(), b"abcdabcd");
        let long: Vec<u8> = (0..100).collect();
        let input = [&[100, 60 << 2, 99][..], &long[..]].concat();
        assert_eq!(decompress(&input).unwrap(), long);
    }

    #[test]
    fn damaged_input_is_refused() {
        for input in [
            &b""[..],
            b"\x05\x10hell",
            b"\x06\x10hello",
            b"\x08\x0cabcd\x01\x05",
            b"\x08\x0cabcd\x01\x00",
            b"\xff\xff\xff\xff\x7f",
        ] {
            assert_eq!(decompress(input), None, "{input:?}");
        }
    }
}
