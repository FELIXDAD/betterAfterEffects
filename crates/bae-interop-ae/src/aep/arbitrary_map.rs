//! PS Arbitrary Map: After Effects keeps its maps in the effect's own data, five tables of 256
//! bytes one after the other (for all three colours, red, green, blue, alpha), as in a map
//! file of Photoshop's. BAE has them in a parameter of its own, as Curves keeps what its
//! pencil drew: `[5 + table, level, value]`, from 0 to 1.

use bae_model::effect::{STATE_ATTR, param_attr};
use bae_model::{AttrMap, AttrSpec, Value};

const EFFECT: &str = "ADBE PS Arbitrary Map";
const PARAM: u32 = 3;
const TABLES: usize = 5;
const LEVELS: usize = 256;
/// The first table's number in the parameter.
const FIRST: f64 = 5.0;

fn unchanged() -> Vec<u8> {
    (0..TABLES).flat_map(|_| 0..=u8::MAX).collect()
}

/// Whether parameter `id` is BAE's own: it goes into the effect's data.
pub(super) fn is_own(match_name: &str, id: u32) -> bool {
    match_name == EFFECT && id == PARAM
}

/// Gives an effect read from After Effects the maps in its data, if they change anything.
pub(crate) fn show(match_name: &str, attrs: &mut AttrMap) {
    let state = attrs.get(STATE_ATTR).and_then(|a| a.value.as_ref());
    let Some(Value::Bytes(state)) = state.filter(|_| match_name == EFFECT) else {
        return;
    };
    if state.len() != TABLES * LEVELS || state[..] == unchanged() {
        return;
    }
    let tables = state.as_chunks::<LEVELS>().0.iter().zip(0..=u8::MAX);
    let points = tables.flat_map(|(table, number)| {
        let values = table.iter().zip(0..=u8::MAX);
        values.flat_map(move |(&value, level)| {
            let share = |v: u8| f64::from(v) / 255.0;
            [FIRST + f64::from(number), share(level), share(value)]
        })
    });
    let value = AttrSpec::with_value(Value::FloatList(points.collect()));
    attrs.insert(param_attr(PARAM).into(), value);
}

/// The effect's data for After Effects, from the parameter; `None` for another effect.
pub(super) fn data(match_name: &str, attrs: &AttrMap) -> Option<Vec<u8>> {
    if match_name != EFFECT {
        return None;
    }
    let mut tables = unchanged();
    let points = attrs.get(&param_attr(PARAM)).and_then(|a| a.value.as_ref());
    if let Some(Value::FloatList(points)) = points {
        for &[table, level, value] in points.as_chunks::<3>().0 {
            let table = table - FIRST;
            if (0.0..TABLES as f64).contains(&table) {
                let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                tables[table as usize * LEVELS + usize::from(byte(level))] = byte(value);
            }
        }
    }
    Some(tables)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_maps_come_back_as_they_were() {
        let mut state = unchanged();
        state[..LEVELS].reverse();
        state[4 * LEVELS + 7] = 200;
        let mut attrs = AttrMap::default();
        let kept = AttrSpec::with_value(Value::Bytes(state.clone().into()));
        attrs.insert(STATE_ATTR.into(), kept);
        show(EFFECT, &mut attrs);
        assert_eq!(data(EFFECT, &attrs), Some(state));
        // What changes nothing is not worth a value.
        let mut attrs = AttrMap::default();
        let kept = AttrSpec::with_value(Value::Bytes(unchanged().into()));
        attrs.insert(STATE_ATTR.into(), kept);
        show(EFFECT, &mut attrs);
        assert!(attrs.get(&param_attr(PARAM)).is_none());
        assert_eq!(data(EFFECT, &attrs), Some(unchanged()));
    }
}
