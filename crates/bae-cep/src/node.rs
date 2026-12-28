//! What the Node stand-ins (`node.js`, for pages with `--enable-nodejs`) ask
//! BAE: the arithmetic of `require("crypto")` and the environment for
//! `process.env`.

use serde_json::{Value, json};
use sha1::Digest as _;

use crate::fs::{base64_decode, base64_encode};

/// `createHash(alg).digest()` of the base64 `data`: `{err: 0, data:
/// <base64 digest>}`, `err` 2 for an unknown algorithm or bad data.
pub fn hash(args: &Value) -> Value {
    let alg = args["alg"].as_str().unwrap_or_default();
    let Some(data) = args["data"].as_str().and_then(base64_decode) else {
        return json!({"err": 2});
    };
    let digest: Vec<u8> = match alg {
        "md5" => md5::compute(&data).0.to_vec(),
        "sha1" => sha1::Sha1::digest(&data).to_vec(),
        "sha224" => sha2::Sha224::digest(&data).to_vec(),
        "sha256" => sha2::Sha256::digest(&data).to_vec(),
        "sha384" => sha2::Sha384::digest(&data).to_vec(),
        "sha512" => sha2::Sha512::digest(&data).to_vec(),
        _ => return json!({"err": 2}),
    };
    json!({"err": 0, "data": base64_encode(&digest)})
}

/// `args[name]`: base64.
fn bytes(args: &Value, name: &str) -> Option<Vec<u8>> {
    args[name].as_str().and_then(base64_decode)
}

/// `pbkdf2Sync`: `{alg, password, salt, rounds, length}`.
pub fn pbkdf2(args: &Value) -> Value {
    let derived = (|| {
        let (password, salt) = (bytes(args, "password")?, bytes(args, "salt")?);
        let rounds = args["rounds"].as_u64().filter(|n| *n > 0)?;
        let length = usize::try_from(args["length"].as_u64()?).ok()?;
        let derive = match args["alg"].as_str()? {
            "sha1" => stretch::<sha1::Sha1>,
            "sha224" => stretch::<sha2::Sha224>,
            "sha256" => stretch::<sha2::Sha256>,
            "sha384" => stretch::<sha2::Sha384>,
            "sha512" => stretch::<sha2::Sha512>,
            _ => return None,
        };
        let block = match args["alg"].as_str()? {
            "sha384" | "sha512" => 128,
            _ => 64,
        };
        Some(derive(&password, &salt, rounds, block, length))
    })();
    match derived {
        Some(key) => json!({"err": 0, "data": base64_encode(&key)}),
        None => json!({"err": 2}),
    }
}

/// RFC 8018, 5.2, with the HMAC of a hash that takes `block` bytes at a time.
fn stretch<D: sha1::Digest + Clone>(
    password: &[u8],
    salt: &[u8],
    rounds: u64,
    block: usize,
    length: usize,
) -> Vec<u8> {
    let mut key = match password.len() > block {
        true => D::digest(password).to_vec(),
        false => password.to_vec(),
    };
    key.resize(block, 0);
    let keyed = |with: u8| {
        let mut hash = D::new();
        hash.update(key.iter().map(|b| b ^ with).collect::<Vec<_>>());
        hash
    };
    let (inner, outer) = (keyed(0x36), keyed(0x5c));
    let mac = |parts: [&[u8]; 2]| {
        let mut hash = inner.clone();
        parts.iter().for_each(|part| hash.update(part));
        let mut outer = outer.clone();
        outer.update(hash.finalize());
        outer.finalize()
    };
    let mut out = Vec::with_capacity(length);
    for part in 1u32.. {
        if out.len() >= length {
            break;
        }
        let mut last = mac([salt, &part.to_be_bytes()]);
        let mut sum = last.to_vec();
        for _ in 1..rounds {
            last = mac([&last, &[]]);
            sum.iter_mut().zip(last.iter()).for_each(|(a, b)| *a ^= b);
        }
        out.extend(sum);
    }
    out.truncate(length);
    out
}

/// `scryptSync` (RFC 7914): `{password, salt, cost, size, lanes, length}`.
pub fn scrypt(args: &Value) -> Value {
    let derived = (|| {
        let (password, salt) = (bytes(args, "password")?, bytes(args, "salt")?);
        let number = |name: &str| usize::try_from(args[name].as_u64()?).ok();
        let (cost, size) = (number("cost")?, number("size")?);
        let (lanes, length) = (number("lanes")?, number("length")?);
        let room = size.checked_mul(128)?.checked_mul(cost)?;
        if cost < 2 || !cost.is_power_of_two() || size == 0 || lanes == 0 || room > 1 << 30 {
            return None;
        }
        let mut blocks = stretch::<sha2::Sha256>(&password, &salt, 1, 64, size * 128 * lanes);
        for lane in blocks.chunks_exact_mut(size * 128) {
            fill_and_mix(lane, cost);
        }
        Some(stretch::<sha2::Sha256>(&password, &blocks, 1, 64, length))
    })();
    match derived {
        Some(key) => json!({"err": 0, "data": base64_encode(&key)}),
        None => json!({"err": 2}),
    }
}

/// `scryptROMix`.
fn fill_and_mix(lane: &mut [u8], cost: usize) {
    let mut x: Vec<u32> = lane
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect();
    let mut kept = Vec::with_capacity(x.len() * cost);
    for _ in 0..cost {
        kept.extend_from_slice(&x);
        mix(&mut x);
    }
    let last = x.len() - 16;
    for _ in 0..cost {
        let at = (x[last] as usize & (cost - 1)) * x.len();
        let picked = &kept[at..at + x.len()];
        x.iter_mut().zip(picked).for_each(|(a, b)| *a ^= b);
        mix(&mut x);
    }
    for (bytes, word) in lane.as_chunks_mut::<4>().0.iter_mut().zip(&x) {
        *bytes = word.to_le_bytes();
    }
}

/// `scryptBlockMix`, with Salsa20/8.
fn mix(x: &mut Vec<u32>) {
    let mut last = [0u32; 16];
    last.copy_from_slice(&x[x.len() - 16..]);
    let (mut even, mut odd) = (Vec::with_capacity(x.len()), Vec::new());
    for (i, block) in x.as_chunks::<16>().0.iter().enumerate() {
        last.iter_mut().zip(block).for_each(|(a, b)| *a ^= b);
        let before = last;
        for _ in 0..4 {
            // The columns, then the rows.
            for (across, down) in [(1, 4), (4, 1)] {
                for i in 0..4 {
                    let at = |n: usize| (i * across + (i + n) % 4 * down) % 16;
                    for (to, a, b, turn) in
                        [(1, 0, 3, 7), (2, 1, 0, 9), (3, 2, 1, 13), (0, 3, 2, 18)]
                    {
                        let sum = last[at(a)].wrapping_add(last[at(b)]);
                        last[at(to)] ^= sum.rotate_left(turn);
                    }
                }
            }
        }
        last.iter_mut()
            .zip(before)
            .for_each(|(a, b)| *a = a.wrapping_add(b));
        if i % 2 == 0 { &mut even } else { &mut odd }.extend_from_slice(&last);
    }
    even.append(&mut odd);
    *x = even;
}

/// A piece of a cipher: `{key, mode, decrypt, iv, data}`, and for `gcm` `{key, iv, also,
/// data}` ([`crate::aes`]).
pub fn aes(args: &Value) -> Value {
    let done = (|| {
        let aes = crate::aes::Aes::new(&bytes(args, "key")?)?;
        let (iv, data) = (bytes(args, "iv")?, bytes(args, "data")?);
        let mode = args["mode"].as_str()?;
        if mode == "gcm" {
            let (start, tag) = aes.gcm(&iv, &bytes(args, "also")?, &data);
            return Some(json!({"start": base64_encode(&start), "tag": base64_encode(&tag)}));
        }
        let ran = aes.run(mode, args["decrypt"] == true, &iv, &data)?;
        Some(json!({"out": base64_encode(&ran.out), "iv": base64_encode(&ran.iv)}))
    })();
    match done {
        Some(data) => json!({"err": 0, "data": data}),
        None => json!({"err": 2}),
    }
}

/// RSA's one operation: `base ^ exponent mod modulus`.
pub fn power(args: &Value) -> Value {
    let done = (|| {
        let (base, modulus) = (bytes(args, "base")?, bytes(args, "modulus")?);
        crate::rsa::pow_mod(&base, &bytes(args, "exponent")?, &modulus)
    })();
    match done {
        Some(data) => json!({"err": 0, "data": base64_encode(&data)}),
        None => json!({"err": 2}),
    }
}

/// `process.env`: BAE's environment, as AE's pages see AE's.
pub fn env() -> Value {
    let vars: serde_json::Map<String, Value> = std::env::vars()
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    json!({"err": 0, "data": vars})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_as_node_gives_them() {
        let abc = base64_encode(b"abc");
        let digest = |alg: &str| {
            let out = hash(&json!({"alg": alg, "data": abc}));
            base64_decode(out["data"].as_str().unwrap()).unwrap()
        };
        let hex = |b: Vec<u8>| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        // Node 17 in AE 26.2: createHash(alg).update("abc").digest("hex").
        assert_eq!(hex(digest("md5")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(digest("sha256")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(out_err(hash(&json!({"alg": "whirlpool", "data": abc}))), 2);
        assert_eq!(out_err(env()), 0);
    }

    /// RFC 6070 and RFC 7914, 11.
    #[test]
    fn passwords_are_stretched() {
        let key = |alg, password: &[u8], salt: &[u8], rounds, length| {
            let args = json!({"alg": alg, "password": base64_encode(password),
                "salt": base64_encode(salt), "rounds": rounds, "length": length});
            let hex = |b: Vec<u8>| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
            hex(base64_decode(pbkdf2(&args)["data"].as_str().unwrap()).unwrap())
        };
        assert_eq!(
            key(
                "sha1",
                b"passwordPASSWORDpassword",
                b"saltSALTsaltSALTsaltSALTsaltSALTsalt",
                4096,
                25
            ),
            "3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038"
        );
        assert_eq!(
            key("sha256", b"passwd", b"salt", 1, 64),
            concat!(
                "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc",
                "49ca9cccf179b645991664b39d77ef317c71b845b1e30bd509112041d3a19783",
            )
        );
        assert_eq!(out_err(pbkdf2(&json!({"alg": "sha256"}))), 2);
    }

    /// RFC 7914, 12.
    #[test]
    fn scrypts_vectors() {
        let key = |password: &[u8], salt: &[u8], cost, size, lanes| {
            let args = json!({"password": base64_encode(password), "salt": base64_encode(salt),
                "cost": cost, "size": size, "lanes": lanes, "length": 16});
            let key = base64_decode(scrypt(&args)["data"].as_str()?)?;
            Some(key.iter().map(|x| format!("{x:02x}")).collect::<String>())
        };
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            key(b"", b"", 16, 1, 1),
            some("77d6576238657b203b19ca42c18a0497")
        );
        assert_eq!(
            key(b"password", b"NaCl", 1024, 8, 16),
            some("fdbabe1c9d3472007856e7190d01e9fe")
        );
        assert_eq!(key(b"", b"", 15, 1, 1), None);
    }

    fn out_err(v: Value) -> i64 {
        v["err"].as_i64().unwrap()
    }
}

/// Node's one-shot zlib operations. The JS stream wrappers pass the
/// accumulated input at end(). Both directions transport bytes, not text.
pub fn zlib(args: &Value) -> Value {
    use flate2::Compression;
    use flate2::read::{
        DeflateDecoder, DeflateEncoder, GzEncoder, MultiGzDecoder, ZlibDecoder, ZlibEncoder,
    };
    use std::io::Read;

    let Some(data) = args["data"].as_str().and_then(base64_decode) else {
        return json!({"err":"ERR_INVALID_ARG_TYPE"});
    };
    let level = match args["level"].as_i64() {
        None | Some(-1) => Compression::default(),
        Some(n @ 0..=9) => Compression::new(n as u32),
        _ => return json!({"err":"ERR_OUT_OF_RANGE"}),
    };
    let input = data.as_slice();
    let reader: Box<dyn Read + '_> = match args["op"].as_str() {
        Some("deflate") => Box::new(ZlibEncoder::new(input, level)),
        Some("inflate") => Box::new(ZlibDecoder::new(input)),
        Some("deflateRaw") => Box::new(DeflateEncoder::new(input, level)),
        Some("inflateRaw") => Box::new(DeflateDecoder::new(input)),
        Some("gzip") => Box::new(GzEncoder::new(input, level)),
        Some("unzip") if !input.starts_with(&[0x1f, 0x8b]) => Box::new(ZlibDecoder::new(input)),
        Some("gunzip" | "unzip") => Box::new(MultiGzDecoder::new(input)),
        _ => return json!({"err":"ERR_METHOD_NOT_IMPLEMENTED"}),
    };
    // Bound expansion before making the base64 copy in the IPC reply.
    const LIMIT: u64 = 64 * 1024 * 1024;
    let limit = args["maxOutputLength"].as_u64().unwrap_or(LIMIT).min(LIMIT);
    let mut result = Vec::new();
    match reader.take(limit + 1).read_to_end(&mut result) {
        Ok(n) if n as u64 > limit => json!({"err":"ERR_BUFFER_TOO_LARGE"}),
        Ok(_) => json!({"data":base64_encode(&result)}),
        Err(_) => json!({"err":"Z_DATA_ERROR"}),
    }
}

#[cfg(test)]
mod codec_tests {
    use super::*;
    #[test]
    fn zlib_round_trips_raw_wrapped_and_gzip() {
        let bytes = base64_encode(b"\0\xffhello\n");
        for (encode, decode) in [
            ("deflate", "inflate"),
            ("deflateRaw", "inflateRaw"),
            ("gzip", "gunzip"),
        ] {
            let compressed = zlib(&json!({"op":encode,"data":bytes,"level":9}));
            let input = &compressed["data"];
            assert_eq!(zlib(&json!({"op":decode,"data":input}))["data"], bytes);
            if encode != "deflateRaw" {
                assert_eq!(zlib(&json!({"op":"unzip","data":input}))["data"], bytes);
            }
            assert_eq!(
                zlib(&json!({"op":decode,"data":input,"maxOutputLength":3}))["err"],
                "ERR_BUFFER_TOO_LARGE"
            );
        }
        assert_eq!(
            zlib(&json!({"op":"gunzip","data":bytes}))["err"],
            "Z_DATA_ERROR"
        );
    }
}
