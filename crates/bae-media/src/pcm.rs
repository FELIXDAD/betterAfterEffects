//! Uncompressed sample layouts the exporters write: AE's Audio Bit Depth
//! (8, 16 or 32 Bit), and 24-bit. Movies name them as `pcm_*` codecs in
//! [`crate::export::AudioEncodeSettings`].

/// One sample's layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pcm {
    /// 8-bit integer: signed in movies, unsigned in WAV files.
    Int8,
    Int16,
    Int24,
    /// 32-bit float.
    Float32,
}

impl Pcm {
    /// The layout for a bit depth (8, 16, 24 or 32).
    pub fn from_bits(bits: u16) -> Option<Self> {
        match bits {
            8 => Some(Self::Int8),
            16 => Some(Self::Int16),
            24 => Some(Self::Int24),
            32 => Some(Self::Float32),
            _ => None,
        }
    }

    /// The layout a movie's `pcm_*` audio codec names.
    pub fn from_codec(codec: &str) -> Option<Self> {
        [Self::Int8, Self::Int16, Self::Int24, Self::Float32]
            .into_iter()
            .find(|p| p.codec() == codec)
    }

    /// The movie audio codec name.
    pub fn codec(self) -> &'static str {
        match self {
            Self::Int8 => "pcm_s8",
            Self::Int16 => "pcm_s16le",
            Self::Int24 => "pcm_s24le",
            Self::Float32 => "pcm_f32le",
        }
    }

    pub fn bits(self) -> u16 {
        match self {
            Self::Int8 => 8,
            Self::Int16 => 16,
            Self::Int24 => 24,
            Self::Float32 => 32,
        }
    }

    pub fn bytes(self) -> u16 {
        self.bits() / 8
    }

    pub fn is_float(self) -> bool {
        self == Self::Float32
    }

    /// Appends `samples` little-endian; integers are scaled by 2^(bits-1) and
    /// clipped, 8-bit ones signed.
    pub fn write(self, samples: &[f32], out: &mut Vec<u8>) {
        out.reserve(samples.len() * usize::from(self.bytes()));
        for &s in samples {
            match self {
                Self::Float32 => out.extend_from_slice(&s.to_le_bytes()),
                Self::Int8 => out.push(int(s, 8) as i8 as u8),
                Self::Int16 => out.extend_from_slice(&(int(s, 16) as i16).to_le_bytes()),
                Self::Int24 => out.extend_from_slice(&int(s, 24).to_le_bytes()[..3]),
            }
        }
    }
}

/// `sample` as a signed `bits`-bit integer.
pub(crate) fn int(sample: f32, bits: u32) -> i32 {
    let full = (1i64 << (bits - 1)) as f64;
    (f64::from(sample) * full).round().clamp(-full, full - 1.0) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_and_codecs() {
        for bits in [8, 16, 24, 32] {
            let pcm = Pcm::from_bits(bits).unwrap();
            assert_eq!(pcm.bits(), bits);
            assert_eq!(Pcm::from_codec(pcm.codec()), Some(pcm));
        }
        assert_eq!(Pcm::from_bits(12), None);
        assert_eq!(Pcm::from_codec("aac"), None);
        let mut out = Vec::new();
        Pcm::Int16.write(&[0.25, -0.5, 1.5], &mut out);
        assert_eq!(out, [0x00, 0x20, 0x00, 0xC0, 0xFF, 0x7F]);
        out.clear();
        Pcm::Int8.write(&[-1.0, 0.5], &mut out);
        assert_eq!(out, [0x80, 0x40]);
        out.clear();
        Pcm::Float32.write(&[0.5], &mut out);
        assert_eq!(out, 0.5f32.to_le_bytes());
    }
}
