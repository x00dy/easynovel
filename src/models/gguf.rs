use std::{fs::File, io::Read, path::Path};

const STRING: u32 = 8;
const ARRAY: u32 = 9;
const UINT32: u32 = 4;
const UINT64: u32 = 10;

pub(super) fn context_limit(path: &Path) -> Option<u32> {
    // Context is normally near the start, before the vocabulary and tensor data.
    let mut prefix = Vec::new();
    File::open(path)
        .ok()?
        .take(512 * 1024)
        .read_to_end(&mut prefix)
        .ok()?;
    metadata_context(&prefix)
}

fn metadata_context(mut input: &[u8]) -> Option<u32> {
    if take(&mut input, 4)? != b"GGUF" || !matches!(u32_field(&mut input)?, 2 | 3) {
        return None;
    }
    take(&mut input, 8)?; // tensor count
    let entries = u64_field(&mut input)?.min(512);
    let mut architecture = None;
    let mut candidates = Vec::new();
    for _ in 0..entries {
        let Some((name, kind)) = string(&mut input).zip(u32_field(&mut input)) else {
            break;
        };
        if name == b"general.architecture" && kind == STRING {
            architecture = Some(string(&mut input)?);
        } else if let Some(arch) = name.strip_suffix(b".context_length")
            && matches!(kind, UINT32 | UINT64)
        {
            let length = if kind == UINT32 {
                u64::from(u32_field(&mut input)?)
            } else {
                u64_field(&mut input)?
            };
            if let Ok(length) = u32::try_from(length)
                && length > 0
            {
                candidates.push((arch, length));
            }
        } else if skip_value(&mut input, kind).is_none() {
            break;
        }
        if let Some(architecture) = architecture
            && let Some((_, length)) = candidates.iter().find(|(arch, _)| *arch == architecture)
        {
            return Some(*length);
        }
    }
    None
}

fn take<'a>(input: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (value, rest) = input.split_at_checked(count)?;
    *input = rest;
    Some(value)
}

fn u32_field(input: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(take(input, 4)?.try_into().ok()?))
}

fn u64_field(input: &mut &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(take(input, 8)?.try_into().ok()?))
}

fn string<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let count = usize::try_from(u64_field(input)?).ok()?;
    take(input, count)
}

fn fixed_size(kind: u32) -> Option<usize> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn skip_value(input: &mut &[u8], kind: u32) -> Option<()> {
    match kind {
        STRING => {
            string(input)?;
        }
        ARRAY => {
            let element = u32_field(input)?;
            let count = usize::try_from(u64_field(input)?).ok()?;
            if element == STRING {
                for _ in 0..count {
                    string(input)?;
                }
            } else {
                take(input, count.checked_mul(fixed_size(element)?)?)?;
            }
        }
        _ => {
            take(input, fixed_size(kind)?)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_context_for_the_declared_architecture() {
        fn append_string(data: &mut Vec<u8>, value: &[u8]) {
            data.extend((value.len() as u64).to_le_bytes());
            data.extend(value);
        }
        let mut data = b"GGUF".to_vec();
        data.extend(3_u32.to_le_bytes());
        data.extend(0_u64.to_le_bytes());
        data.extend(3_u64.to_le_bytes());
        append_string(&mut data, b"gemma4.context_length");
        data.extend(UINT64.to_le_bytes());
        data.extend(131_072_u64.to_le_bytes());
        append_string(&mut data, b"tokenizer.tokens");
        data.extend(ARRAY.to_le_bytes());
        data.extend(STRING.to_le_bytes());
        data.extend(2_u64.to_le_bytes());
        append_string(&mut data, b"hello");
        append_string(&mut data, b"world");
        append_string(&mut data, b"general.architecture");
        data.extend(STRING.to_le_bytes());
        append_string(&mut data, b"gemma4");
        assert_eq!(metadata_context(&data), Some(131_072));
        data.truncate(data.len() - 1);
        assert_eq!(metadata_context(&data), None);
    }
}
