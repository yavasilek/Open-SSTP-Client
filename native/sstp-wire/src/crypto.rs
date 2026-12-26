//! MS-CHAPv2 (RFC 2759), MPPE keys (RFC 3079) and SSTP Crypto Binding.
//! Legacy primitives are confined to the protocol that requires them.
use crate::Result;
use des::{
    cipher::{BlockEncrypt, KeyInit},
    Des,
};
use hmac::{Hmac, Mac};
use md4::Md4;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut hash = Sha1::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

pub struct Challenge {
    pub id: u8,
    pub peer: [u8; 16],
    pub response: [u8; 24],
    expected: [u8; 42],
    pub keys: Zeroizing<[u8; 32]>,
}

impl Challenge {
    pub fn new(id: u8, server: &[u8], username: &str, password: &str) -> Result<Self> {
        let mut peer = [0u8; 16];
        getrandom::getrandom(&mut peer).map_err(|_| "CHAP: Random source unavailable")?;
        Ok(Self::compute(id, server, peer, username, password))
    }

    fn compute(id: u8, server: &[u8], peer: [u8; 16], username: &str, password: &str) -> Self {
        let user = username.rsplit('\\').next().unwrap_or_default();
        let challenge = sha1(&[&peer, server, user.as_bytes()]);
        let pass = Zeroizing::new(
            password
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let mut padded = Zeroizing::new([0u8; 21]);
        padded[..16].copy_from_slice(&Md4::digest(&*pass));
        let hash_hash = Zeroizing::new(<[u8; 16]>::from(Md4::digest(&padded[..16])));
        let mut response = [0; 24];
        for (key, out) in padded.chunks_exact(7).zip(response.chunks_exact_mut(8)) {
            let mut expanded = [0; 8];
            // DES has one parity bit per byte. The cipher ignores those bits.
            for i in 0..8 {
                let left = if i == 7 { 0 } else { key[i] >> i };
                let right = if i == 0 { 0 } else { key[i - 1] << (8 - i) };
                expanded[i] = (left | right) & 0xfe;
            }
            out.copy_from_slice(&challenge[..8]);
            Des::new((&expanded).into()).encrypt_block(out.into());
            expanded.zeroize();
        }
        let proof = sha1(&[
            &*hash_hash,
            &response,
            b"Magic server to client signing constant",
        ]);
        let proof = sha1(&[
            &proof,
            &challenge[..8],
            b"Pad to make it do more than one iteration",
        ]);
        let mut expected = [0; 42];
        expected[..2].copy_from_slice(b"S=");
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        for (pair, byte) in expected[2..].chunks_exact_mut(2).zip(proof) {
            pair[0] = HEX[(byte >> 4) as usize];
            pair[1] = HEX[(byte & 15) as usize];
        }
        let master = Zeroizing::new(sha1(&[
            &*hash_hash,
            &response,
            b"This is the MPPE Master Key",
        ]));
        let mut keys = Zeroizing::new([0; 32]);
        let directions: [&[u8]; 2] = [
            b"On the client side, this is the send key; on the server side, it is the receive key.",
            b"On the client side, this is the receive key; on the server side, it is the send key.",
        ];
        for (key, direction) in keys.chunks_exact_mut(16).zip(directions) {
            let digest = Zeroizing::new(sha1(&[&master[..16], &[0; 40], direction, &[0xf2; 40]]));
            key.copy_from_slice(&digest[..16]);
        }
        Self {
            id,
            peer,
            response,
            expected,
            keys,
        }
    }

    pub fn verify(&self, id: u8, message: &[u8]) -> Result<()> {
        if self.id != id
            || !message
                .get(..42)
                .is_some_and(|m| bool::from(m.ct_eq(&self.expected)))
        {
            return Err("MSCHAPV2: ERR_VERIFICATION_FAILED");
        }
        Ok(())
    }
}

fn mac(algorithm: u8, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    macro_rules! sign {
        ($digest:ty) => {{
            let mut h = <Hmac<$digest> as Mac>::new_from_slice(key)
                .map_err(|_| "SSTP_HASH: Invalid key")?;
            h.update(data);
            h.finalize().into_bytes().to_vec()
        }};
    }
    Ok(match algorithm {
        1 => sign!(Sha1),
        2 => sign!(Sha256),
        _ => return Err("SSTP_HASH: ERR_UNKNOWN_TYPE"),
    })
}

pub fn call_connected(
    algorithm: u8,
    nonce: &[u8; 32],
    cert: &[u8],
    keys: &[u8; 32],
) -> Result<Vec<u8>> {
    let mut frame = vec![0; 112];
    frame[..12].copy_from_slice(&[0x10, 1, 0, 112, 0, 4, 0, 1, 0, 3, 0, 104]);
    frame[15] = algorithm;
    frame[16..48].copy_from_slice(nonce);
    let digest = match algorithm {
        1 => Sha1::digest(cert).to_vec(),
        2 => Sha256::digest(cert).to_vec(),
        _ => return Err("SSTP_HASH: ERR_UNKNOWN_TYPE"),
    };
    frame[48..48 + digest.len()].copy_from_slice(&digest);
    let mut seed = b"SSTP inner method derived CMK".to_vec();
    seed.extend([digest.len() as u8, 0, 1]);
    let cmk = Zeroizing::new(mac(algorithm, keys, &seed)?);
    let binding = mac(algorithm, &cmk, &frame)?;
    frame[80..80 + binding.len()].copy_from_slice(&binding);
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc2759_section_9_and_rfc3079() {
        let server = [
            0x5b, 0x5d, 0x7c, 0x7d, 0x7b, 0x3f, 0x2f, 0x3e, 0x3c, 0x2c, 0x60, 0x21, 0x32, 0x26,
            0x26, 0x28,
        ];
        let peer = [
            0x21, 0x40, 0x23, 0x24, 0x25, 0x5e, 0x26, 0x2a, 0x28, 0x29, 0x5f, 0x2b, 0x3a, 0x33,
            0x7c, 0x7e,
        ];
        let c = Challenge::compute(7, &server, peer, "User", "clientPass");
        assert_eq!(
            c.response,
            [
                0x82, 0x30, 0x9e, 0xcd, 0x8d, 0x70, 0x8b, 0x5e, 0xa0, 0x8f, 0xaa, 0x39, 0x81, 0xcd,
                0x83, 0x54, 0x42, 0x33, 0x11, 0x4a, 0x3d, 0x85, 0xd6, 0xdf
            ]
        );
        let success = b"S=407A5589115FD0D6209F510FE9C04566932CDA56 M=ok";
        c.verify(7, success).unwrap();
        assert!(c.verify(8, success).is_err());
        assert!(c.verify(7, b"S=invalid").is_err());
        assert_eq!(
            &c.keys[16..],
            &[
                0x8b, 0x7c, 0xdc, 0x14, 0x9b, 0x99, 0x3a, 0x1b, 0xa1, 0x18, 0xcb, 0x15, 0x3f, 0x56,
                0xdc, 0xcb
            ]
        );
    }
}
