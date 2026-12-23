//! Flat custom parameter records saved by AE's EXR effects.
use bae_model::{
    Value,
    effect::exr::{self, CryptoSelection, Route, Routing},
};

fn c_string(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes.split_at(bytes.iter().position(|&b| b == 0)?).0).ok()
}

/// The entries of a matte list as Cryptomatte writes it (Nuke's): comma
/// separated, quoted when they hold a space or a comma, `\` escaping `"` and
/// `\` inside quotes.
fn matte_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(|c| *c == ' ').is_some() {}
        let mut item = String::new();
        if chars.next_if_eq(&'"').is_some() {
            while let Some(c) = chars.next() {
                match c {
                    '\\' => item.extend(chars.next()),
                    '"' => break,
                    c => item.push(c),
                }
            }
            while chars.next_if(|c| *c != ',').is_some() {}
        } else {
            while let Some(c) = chars.next_if(|c| *c != ',') {
                item.push(c);
            }
        }
        if !item.is_empty() {
            out.push(item);
        }
        if chars.next().is_none() {
            return out;
        }
    }
}

pub(super) fn decode(name: &str, data: &[u8]) -> Option<Value> {
    if name == "Cryptomatte-0001" {
        // "cry1", the pass name, then the manifest and the selection, each
        // with its length (and a hash).
        if data.get(..4)? != b"cry1" {
            return None;
        }
        let layer = c_string(data.get(32..96)?)?.to_owned();
        let length = |offset| {
            Some(u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?) as usize)
        };
        let manifest_end = 112usize.checked_add(length(96)?)?;
        let manifest: std::collections::HashMap<String, String> =
            serde_json::from_str(c_string(data.get(112..manifest_end)?)?).unwrap_or_default();
        let text = c_string(data.get(manifest_end..manifest_end.checked_add(length(104)?)?)?)?;
        // AE's selection names the mattes; `<hex>` for an ID without a name.
        let objects = matte_list(text)
            .iter()
            .filter_map(
                |item| match item.strip_prefix('<').and_then(|i| i.strip_suffix('>')) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok().map(exr::encoded_id),
                    None => Some(match manifest.get(item) {
                        Some(hex) => exr::encoded_id(u32::from_str_radix(hex, 16).ok()?),
                        None => exr::name_id(item),
                    }),
                },
            )
            .collect();
        Some(exr::value(&CryptoSelection { layer, objects }))
    } else {
        if data.len() != 688 {
            return None;
        }
        let mut routing = Routing::default();
        for (dest, record) in routing
            .channels
            .iter_mut()
            .zip(data[32..].as_chunks::<164>().0)
        {
            *dest = match record[0] {
                1 => Route::Channel(c_string(&record[35..])?.into()),
                2 => Route::Copy,
                _ => return None,
            };
        }
        Some(exr::value(&routing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_multiple_ids_and_ignores_truncated_custom_records() {
        let layer = b"CryptoAsset";
        let list = b"<3f800000>, <40000000>\0";
        let mut record = vec![0; 113];
        record[..4].copy_from_slice(b"cry1");
        record[32..32 + layer.len()].copy_from_slice(layer);
        record[96..100].copy_from_slice(&1u32.to_le_bytes());
        record[104..108].copy_from_slice(&(list.len() as u32).to_le_bytes());
        record.extend(list);
        let value = decode("Cryptomatte-0001", &record).unwrap();
        let selection: CryptoSelection = exr::read(Some(&value));
        assert_eq!(selection.layer, "CryptoAsset");
        assert_eq!(selection.objects, [1f32.to_bits(), 2f32.to_bits()].into());
        record.pop();
        assert!(decode("Cryptomatte-0001", &record).is_none());
    }

    /// AE saves the names it shows: plain, quoted with escapes, and `<hex>`
    /// for an unnamed ID; a name the manifest lacks is hashed.
    #[test]
    fn imports_selected_names_through_the_manifest_or_their_hash() {
        assert_eq!(
            matte_list(r#"bunny, "a, b", "say \"hi\"",<3f800000>,"#),
            ["bunny", "a, b", r#"say "hi""#, "<3f800000>"]
        );
        let manifest = br#"{"bunny":"13851a76","odd":"00000002"}"#;
        let list = b"bunny, odd, bush\0";
        let mut record = vec![0; 112];
        record[..4].copy_from_slice(b"cry1");
        record[32..45].copy_from_slice(b"uCryptoObject");
        record[96..100].copy_from_slice(&(manifest.len() as u32 + 1).to_le_bytes());
        record[104..108].copy_from_slice(&(list.len() as u32).to_le_bytes());
        record.extend(manifest);
        record.push(0);
        record.extend(list);
        let selection: CryptoSelection =
            exr::read(Some(&decode("Cryptomatte-0001", &record).unwrap()));
        assert_eq!(selection.layer, "uCryptoObject");
        assert_eq!(
            selection.objects,
            [0x1385_1a76, exr::encoded_id(2), exr::name_id("bush")].into()
        );
    }

    #[test]
    fn imports_four_independent_channel_actions() {
        let mut record = [0u8; 688];
        // AE can save process-local header bytes before the four channel records.
        record[0] = 0x90;
        for (i, (action, name)) in [(1, "Pass.Y"), (2, ""), (1, "Pass.X"), (1, "Pass.A")]
            .iter()
            .enumerate()
        {
            let at = 32 + i * 164;
            record[at] = *action;
            record[at + 35..at + 35 + name.len()].copy_from_slice(name.as_bytes());
        }
        let v = decode("EXtractoR-0013", &record).unwrap();
        let routing: Routing = exr::read(Some(&v));
        assert_eq!(
            routing.channels,
            [
                Route::Channel("Pass.Y".into()),
                Route::Copy,
                Route::Channel("Pass.X".into()),
                Route::Channel("Pass.A".into())
            ]
        );
    }
}
