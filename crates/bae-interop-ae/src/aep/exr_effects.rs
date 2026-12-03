//! Flat custom parameter records saved by AE's EXR effects.
use bae_model::{
    Value,
    effect::exr::{self, CryptoSelection, Route, Routing},
};

fn c_string(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes.split_at(bytes.iter().position(|&b| b == 0)?).0).ok()
}

pub(super) fn decode(name: &str, data: &[u8]) -> Option<Value> {
    if name == "Cryptomatte-0001" {
        if data.get(..4)? != b"cry1" {
            return None;
        }
        let layer = c_string(data.get(32..96)?)?.to_owned();
        let length = |offset| {
            Some(u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?) as usize)
        };
        let start = 112usize.checked_add(length(96)?)?;
        let text = c_string(data.get(start..start.checked_add(length(104)?)?)?)?;
        let mut objects = std::collections::BTreeSet::new();
        for token in text.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            let hex = token.strip_prefix('<')?.strip_suffix('>')?;
            objects.insert(exr::encoded_id(u32::from_str_radix(hex, 16).ok()?));
        }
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
