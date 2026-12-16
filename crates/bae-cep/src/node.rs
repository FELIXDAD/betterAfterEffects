//! What the Node stand-ins (`node.js`, for pages with `--enable-nodejs`) ask
//! BAE: digests for `require("crypto")` and the environment for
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
