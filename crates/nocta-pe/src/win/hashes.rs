//! Hashfunktionen für bcrypt (CNG) und advapi32 (CryptoAPI): MD5, SHA-1, SHA-256/384/512.
//! Die Rechenwerke kommen aus den RustCrypto-Bibliotheken (D-031, wie p256).

use sha2::Digest;

#[derive(Clone)]
pub enum Hasher {
    Md5(md5::Md5),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha384(sha2::Sha384),
    Sha512(sha2::Sha512),
}

impl Hasher {
    /// Nach CNG-Namen („SHA256“, „MD5“ …), ohne Beachtung der Schreibweise
    pub fn by_name(n: &str) -> Option<Hasher> {
        Some(match n.to_ascii_uppercase().as_str() {
            "MD5" => Hasher::Md5(Default::default()),
            "SHA1" => Hasher::Sha1(Default::default()),
            "SHA256" => Hasher::Sha256(Default::default()),
            "SHA384" => Hasher::Sha384(Default::default()),
            "SHA512" => Hasher::Sha512(Default::default()),
            _ => return None,
        })
    }
    /// Nach CryptoAPI-ALG_ID (CALG_MD5 0x8003, CALG_SHA1 0x8004, CALG_SHA_256/384/512 0x800C–E)
    pub fn by_alg_id(id: u32) -> Option<Hasher> {
        Self::by_name(match id {
            0x8003 => "MD5",
            0x8004 => "SHA1",
            0x800C => "SHA256",
            0x800D => "SHA384",
            0x800E => "SHA512",
            _ => return None,
        })
    }
    pub fn len(&self) -> usize {
        match self {
            Hasher::Md5(_) => 16,
            Hasher::Sha1(_) => 20,
            Hasher::Sha256(_) => 32,
            Hasher::Sha384(_) => 48,
            Hasher::Sha512(_) => 64,
        }
    }
    pub fn block_len(&self) -> usize {
        match self {
            Hasher::Sha384(_) | Hasher::Sha512(_) => 128,
            _ => 64,
        }
    }
    /// CryptoAPI-ALG_ID
    pub fn alg_id(&self) -> u32 {
        match self {
            Hasher::Md5(_) => 0x8003,
            Hasher::Sha1(_) => 0x8004,
            Hasher::Sha256(_) => 0x800C,
            Hasher::Sha384(_) => 0x800D,
            Hasher::Sha512(_) => 0x800E,
        }
    }
    pub fn update(&mut self, d: &[u8]) {
        match self {
            Hasher::Md5(h) => h.update(d),
            Hasher::Sha1(h) => h.update(d),
            Hasher::Sha256(h) => h.update(d),
            Hasher::Sha384(h) => h.update(d),
            Hasher::Sha512(h) => h.update(d),
        }
    }
    pub fn finish(self) -> Vec<u8> {
        match self {
            Hasher::Md5(h) => h.finalize().to_vec(),
            Hasher::Sha1(h) => h.finalize().to_vec(),
            Hasher::Sha256(h) => h.finalize().to_vec(),
            Hasher::Sha384(h) => h.finalize().to_vec(),
            Hasher::Sha512(h) => h.finalize().to_vec(),
        }
    }
}

/// Hash mit optionalem HMAC nach RFC 2104: H((K ^ opad) ‖ H((K ^ ipad) ‖ Nachricht)).
/// Schlüssel länger als die Blocklänge werden zuerst gehasht.
#[derive(Clone)]
pub struct Mac {
    inner: Hasher,
    outer: Option<Hasher>,
}

impl Mac {
    /// `fresh` muss ein unbenutztes Rechenwerk sein (Vorlage des Algorithmus).
    pub fn new(fresh: &Hasher, key: Option<&[u8]>) -> Mac {
        let Some(key) = key else { return Mac { inner: fresh.clone(), outer: None } };
        let bl = fresh.block_len();
        let mut k = if key.len() > bl {
            let mut h = fresh.clone();
            h.update(key);
            h.finish()
        } else {
            key.to_vec()
        };
        k.resize(bl, 0);
        let mut inner = fresh.clone();
        inner.update(&k.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>());
        let mut outer = fresh.clone();
        outer.update(&k.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>());
        Mac { inner, outer: Some(outer) }
    }
    pub fn len(&self) -> usize {
        self.inner.len()
    }
    pub fn block_len(&self) -> usize {
        self.inner.block_len()
    }
    pub fn update(&mut self, d: &[u8]) {
        self.inner.update(d)
    }
    pub fn finish(self) -> Vec<u8> {
        let d = self.inner.finish();
        match self.outer {
            None => d,
            Some(mut o) => {
                o.update(&d);
                o.finish()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hex(v: &[u8]) -> String {
        v.iter().map(|b| format!("{b:02x}")).collect()
    }
    #[test]
    fn bekannte_werte() {
        let mut h = Hasher::by_name("sha256").unwrap();
        h.update(b"abc");
        assert_eq!(hex(&h.finish()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let mut m = Hasher::by_alg_id(0x8003).unwrap();
        m.update(b"abc");
        assert_eq!(hex(&m.finish()), "900150983cd24fb0d6963f7d28e17f72");
    }
    #[test]
    fn hmac_rfc4231() {
        // RFC 4231, Testfall 2
        let f = Hasher::by_name("SHA256").unwrap();
        let mut m = Mac::new(&f, Some(b"Jefe"));
        m.update(b"what do ya want for nothing?");
        assert_eq!(hex(&m.finish()), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        // Testfall 6: Schlüssel länger als ein Block
        let mut m = Mac::new(&f, Some(&[0xaa; 131]));
        m.update(b"Test Using Larger Than Block-Size Key - Hash Key First");
        assert_eq!(hex(&m.finish()), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    }
}
