use std::{fs, io::Read, path::Path};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::ZlibDecoder;
use serde::Deserialize;
use uuid::Uuid;

use crate::i18n::{Key as T, Text};
use crate::story::Character;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAX_FILE: usize = 20 * 1024 * 1024;
const MAX_METADATA: usize = 2 * 1024 * 1024;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Fields {
    name: String,
    description: String,
    personality: String,
    scenario: String,
    first_mes: String,
    mes_example: String,
    system_prompt: String,
    post_history_instructions: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Document {
    Wrapped { data: Fields },
    Plain(Fields),
}

pub fn import(file: &Path, root: &Path) -> Result<Character> {
    let mut bytes = Vec::new();
    fs::File::open(file)?
        .take(MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_FILE, Text::from(T::CardTooLarge));
    let png = bytes.starts_with(PNG);
    let mut card = if png {
        from_png(&bytes)?
    } else {
        from_json(&bytes)?
    };
    if png {
        let id = Uuid::new_v4();
        let folder = root.join("portraits");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join(format!("{id}.png")), bytes)?;
        card.portrait = Some(id);
    }
    Ok(card)
}

pub fn portrait(root: &Path, id: Uuid) -> Option<String> {
    let bytes = fs::read(root.join("portraits").join(format!("{id}.png"))).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

fn from_json(bytes: &[u8]) -> Result<Character> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let (Document::Wrapped { data: f } | Document::Plain(f)) =
        serde_json::from_slice(bytes).context(Text::from(T::InvalidCardJson))?;
    ensure!(
        !f.name.trim().is_empty(),
        Text::from(T::MissingCharacterName)
    );
    Ok(Character {
        name: f.name,
        description: f.description,
        personality: f.personality,
        scenario: f.scenario,
        greeting: f.first_mes,
        examples: f.mes_example,
        instructions: f.system_prompt,
        after_history: f.post_history_instructions,
        portrait: None,
    })
}

fn from_png(bytes: &[u8]) -> Result<Character> {
    let mut chunks = &bytes[PNG.len()..];
    let mut v3 = None;
    let mut legacy = None;
    while chunks.len() >= 12 {
        let len = u32::from_be_bytes(chunks[..4].try_into()?) as usize;
        ensure!(len <= chunks.len() - 12, Text::from(T::DamagedPng));
        let code = &chunks[4..8];
        let data = &chunks[8..8 + len];
        chunks = &chunks[len + 12..];
        if code == b"IEND" {
            break;
        }
        let Some(separator) = data.iter().position(|&byte| byte == 0) else {
            continue;
        };
        let target = match &data[..separator] {
            b"ccv3" => &mut v3,
            b"chara" => &mut legacy,
            _ => continue,
        };
        let data = &data[separator + 1..];
        *target = match code {
            b"tEXt" => Some(Ok(data.to_vec())),
            b"zTXt" if data.first() == Some(&0) => Some(inflate(&data[1..])),
            b"iTXt" => Some(international_text(data)),
            _ => continue,
        };
    }
    let decode = |data: Result<Vec<u8>>| -> Result<Character> {
        let data = data?;
        ensure!(
            data.len() <= MAX_METADATA,
            Text::from(T::PngMetadataTooLarge)
        );
        let encoded: Vec<_> = data
            .into_iter()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        let bytes = STANDARD
            .decode(&encoded)
            .context(Text::from(T::InvalidCardBase64))?;
        if bytes.first() == Some(&0x78) {
            from_json(&inflate(&bytes)?)
        } else {
            from_json(&bytes)
        }
    };
    match (v3.map(decode), legacy.map(decode)) {
        (Some(Ok(card)), _) | (_, Some(Ok(card))) => Ok(card),
        (Some(Err(error)), _) | (_, Some(Err(error))) => Err(error),
        _ => bail!(Text::from(T::MissingPngCard)),
    }
}

fn inflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut text = Vec::new();
    ZlibDecoder::new(data)
        .take(MAX_METADATA as u64 + 1)
        .read_to_end(&mut text)?;
    ensure!(
        text.len() <= MAX_METADATA,
        Text::from(T::PngMetadataTooLarge)
    );
    Ok(text)
}

fn international_text(data: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 2 && data[1] == 0,
        Text::from(T::InvalidPngText)
    );
    let text = data[2..]
        .splitn(3, |byte| *byte == 0)
        .nth(2)
        .context(Text::from(T::InvalidPngText))?;
    match data[0] {
        0 => Ok(text.to_vec()),
        1 => inflate(text),
        _ => bail!(Text::from(T::InvalidPngText)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text_chunk(target: &mut Vec<u8>, keyword: &[u8], card: &serde_json::Value) {
        let encoded = STANDARD.encode(serde_json::to_vec(card).unwrap());
        let size = (keyword.len() + 1 + encoded.len()) as u32;
        target.extend(size.to_be_bytes());
        target.extend(b"tEXt");
        target.extend(keyword);
        target.push(0);
        target.extend(encoded.as_bytes());
        target.extend([0; 4]);
    }

    #[test]
    fn png_import_prefers_v3_and_saves_the_portrait() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("character.png");
        let mut bytes = PNG.to_vec();
        text_chunk(
            &mut bytes,
            b"chara",
            &json!({"spec": "chara_card_v2", "data": {"name": "Прежнее имя"}}),
        );
        text_chunk(
            &mut bytes,
            b"ccv3",
            &json!({"spec": "chara_card_v3", "data": {"name": "Мира", "first_mes": "Здравствуй, {{user}}."}}),
        );
        fs::write(&file, &bytes).unwrap();
        let card = import(&file, root.path()).unwrap();
        assert_eq!(card.name, "Мира");
        assert_eq!(card.greeting, "Здравствуй, {{user}}.");
        let saved = portrait(root.path(), card.portrait.unwrap()).unwrap();
        assert_eq!(
            saved,
            format!("data:image/png;base64,{}", STANDARD.encode(bytes))
        );
    }

    #[test]
    fn png_import_falls_back_to_v2_when_v3_is_invalid() {
        let mut bytes = PNG.to_vec();
        text_chunk(&mut bytes, b"ccv3", &json!({"data": {}}));
        text_chunk(
            &mut bytes,
            b"chara",
            &json!({"data": {"name": "Мира", "description": "Проводник"}}),
        );
        let card = from_png(&bytes).unwrap();
        assert_eq!(card.name, "Мира");
        assert_eq!(card.description, "Проводник");
        assert!(from_png(PNG).is_err());
    }
}
