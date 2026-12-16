use super::*;

fn components(v: &Value) -> Result<Vec<f64>> {
    match v {
        Value::Vec2(x) => Ok(x.to_vec()),
        Value::Vec3(x) => Ok(x.to_vec()),
        Value::Float(x) => Ok(vec![*x]),
        Value::Int(n) => Ok(vec![*n as f64]),
        Value::FloatList(x) if (1..=4).contains(&x.len()) => Ok(x.clone()),
        _ => Err(format_error("expected a numeric AE property")),
    }
}
fn interpolation(i: Interpolation) -> u8 {
    match i {
        Interpolation::Linear => 1,
        Interpolation::Bezier => 2,
        Interpolation::Hold => 3,
    }
}
impl Chunks {
    pub(super) fn group(name: &str) -> Self {
        let mut out = Self::default();
        out.number(b"tdsb", 1);
        let mut s = Self::default();
        s.text(name);
        out.leaf(b"tdsn", &s.0);
        out
    }
    pub(super) fn match_name(&mut self, mn: &str) {
        let mut b = [0; 40];
        fixed(&mut b, mn);
        self.leaf(b"tdmn", &b);
    }
    pub(super) fn end(mut self) -> Self {
        self.match_name("ADBE Group End");
        self
    }
    pub(super) fn property(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 3],
    ) -> Result<()> {
        let Some(v) = a
            .keyframes
            .values()
            .next()
            .map(|k| &k.value)
            .or(a.value.as_ref())
        else {
            return Err(format_error(format!("missing value for {mn}")));
        };
        if a.expression.is_some() {
            return Err(format_error(format!("expression on {mn}")));
        }
        let values = components(v)?;
        let dims = values.len();
        let spatial = matches!(mn, "ADBE Position" | "ADBE Anchor Point");
        let animated = !a.keyframes.is_empty();
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, dims as u8]);
        info[5] = u8::from(!animated) | if spatial { 14 } else { 0 };
        if spatial {
            info[7] = 3;
            info[8..12].fill(255);
        } else {
            info[9] = 1;
            info[10..12].fill(255);
        }
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for offset in [24, 32, 40, 48] {
            double(&mut info, offset, 1.);
        }
        info[59] = 8;
        info[60] = 9;
        info[68] = u8::from(animated);
        prop.leaf(b"tdb4", &info);
        let unit = |i: usize| units[i.min(2)];
        if !animated {
            let mut data = vec![0; if spatial { 24 * dims } else { 40 * dims }];
            for (i, v) in values.iter().enumerate() {
                double(&mut data, i * 8, *v / unit(i));
            }
            prop.leaf(b"cdat", &data);
        } else {
            let stride = if spatial {
                56 + 24 * dims
            } else {
                8 + 40 * dims
            };
            let mut keys = Vec::with_capacity(a.keyframes.len() * stride);
            for (time, k) in &a.keyframes {
                let mut key = vec![0; stride];
                word(&mut key, 0, timing.local(time.as_seconds())?);
                key[4] = interpolation(k.interp_in);
                key[5] = interpolation(k.interp_out);
                let flags = u16::from(k.flags.temporal_continuous) << 3
                    | u16::from(k.flags.temporal_auto_bezier) << 4
                    | u16::from(k.flags.roving) << 5
                    | u16::from(k.label) << 6;
                put(&mut key, 6, flags.to_be_bytes());
                let vals = components(&k.value)?;
                if vals.len() != dims {
                    return Err(format_error(format!("inconsistent key dimensions on {mn}")));
                }
                if spatial {
                    key[7] |= 7;
                    key[11] = u8::from(k.flags.spatial_continuous)
                        | (u8::from(k.flags.spatial_auto_bezier) << 1);
                }
                for (i, v) in vals.into_iter().enumerate() {
                    let at = if spatial { 56 } else { 8 };
                    double(&mut key, at + 8 * i, v / unit(i));
                    if spatial && i < 3 {
                        for (j, tan) in [k.spatial_in, k.spatial_out].into_iter().enumerate() {
                            if let Some(tan) = tan {
                                double(&mut key, at + 8 * ((j + 1) * dims + i), tan[i] / unit(i));
                            }
                        }
                    }
                }
                let n = if spatial { 1 } else { dims };
                for (side, eases) in [&k.ease_in, &k.ease_out].into_iter().enumerate() {
                    for (i, ease) in eases.iter().take(n).enumerate() {
                        let at = if spatial { 24 } else { 8 + 8 * dims };
                        let pos = at + 8 * (2 * side * n + i);
                        double(&mut key, pos, ease.speed / unit(i));
                        double(&mut key, pos + n * 8, ease.influence / 100.);
                    }
                }
                keys.extend(key);
            }
            prop.records(stride as u32, 4, &keys);
        }
        if matches!(mn, "ADBE Scale" | "ADBE Opacity") {
            prop.leaf(b"tdum", &[0; 8]);
            prop.leaf(
                b"tduM",
                &(if mn == "ADBE Opacity" { 100f64 } else { 0. }).to_be_bytes(),
            );
        }
        self.match_name(mn);
        self.list(b"tdbs", prop);
        Ok(())
    }
}
