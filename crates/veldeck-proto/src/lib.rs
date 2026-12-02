pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/veldeck.v1.rs"));
}

pub const PROTOCOL_VERSION_V1: u32 = 1;
pub const NOISE_BINDING_DOMAIN: &[u8] = b"veldeck-noise-v1:";
