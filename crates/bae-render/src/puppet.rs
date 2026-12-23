//! Puppet pins as the renderer sees them (the Puppet effect, `ADBE FreePin3`).
//! The comp conversion packs the effect's `PuppetPin` prims, evaluated at the
//! frame, into the effect's parameter [`PINS_PARAM`]; the effect unpacks
//! them. Packing keeps them in the effect's parameters, so the frame cache
//! sees every change.

pub use bae_anim::puppet::{Pin, PinKind, pins};
use bae_model::Value;
use glam::DVec2;

/// The Puppet effect's matchName.
pub const PUPPET_EFFECT: &str = "ADBE FreePin3";
/// The effect parameter holding the packed pins (AE parameters start at 1).
pub const PINS_PARAM: u32 = 0;

/// Floats per packed pin.
const STRIDE: usize = 10;

/// A kind as a packed number.
fn code(kind: PinKind) -> f64 {
    f64::from(kind as u8)
}

fn kind_of(code: f64) -> PinKind {
    match code.round() as i64 {
        1 => PinKind::Starch,
        2 => PinKind::Bend,
        3 => PinKind::Advanced,
        4 => PinKind::Overlap,
        _ => PinKind::Position,
    }
}

/// The pins as one parameter value.
pub fn pack(pins: &[Pin]) -> Value {
    let mut f = Vec::with_capacity(pins.len() * STRIDE);
    for p in pins {
        f.extend([
            code(p.kind),
            p.rest.x,
            p.rest.y,
            p.position.x,
            p.position.y,
            p.scale,
            p.rotation,
            p.amount,
            p.extent,
            p.in_front,
        ]);
    }
    Value::FloatList(f)
}

/// The pins [`pack`] packed.
pub fn unpack(v: &Value) -> Vec<Pin> {
    let Value::FloatList(f) = v else {
        return Vec::new();
    };
    f.as_chunks::<STRIDE>()
        .0
        .iter()
        .map(|c| Pin {
            kind: kind_of(c[0]),
            rest: DVec2::new(c[1], c[2]),
            position: DVec2::new(c[3], c[4]),
            scale: c[5],
            rotation: c[6],
            amount: c[7],
            extent: c[8],
            in_front: c[9],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_round_trip() {
        let pins = [
            Pin {
                kind: PinKind::Starch,
                rest: DVec2::new(1.0, 2.0),
                position: DVec2::new(3.0, 4.0),
                scale: 100.0,
                rotation: 0.0,
                amount: 0.3,
                extent: 15.0,
                in_front: 0.0,
            },
            Pin {
                kind: PinKind::Overlap,
                rest: DVec2::new(5.0, 6.0),
                position: DVec2::new(5.0, 6.0),
                scale: 100.0,
                rotation: 0.0,
                amount: 0.3,
                extent: 20.0,
                in_front: 50.0,
            },
        ];
        assert_eq!(unpack(&pack(&pins)), pins);
    }
}
