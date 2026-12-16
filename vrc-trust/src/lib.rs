#![no_std]
//! Renewal path only. rustls-webpki validates the path and DNS name, while
//! RustCrypto provides the same no_std elliptic curves as embedded-tls.
use core::time::Duration;
use der::Decode;
use embedded_tls::{
    Aes128GcmSha256, Certificate, CertificateEntryRef, CertificateRef, CertificateVerifyRef,
    CryptoProvider, CryptoRngCore, NoClock, TlsError, TlsVerifier,
    der_certificate::{DecodedCertificate, Time},
    pki::CertVerifier,
};
use p256::ecdsa::signature::Verifier;
use rustls_pki_types::{
    AlgorithmIdentifier, CertificateDer, InvalidSignature, ServerName,
    SignatureVerificationAlgorithm, UnixTime, alg_id,
};
use sha2::Sha256;

pub const ROOT: &[u8] = include_bytes!("../usertrust-ecc.der");
pub const HOSTS: [&str; 2] = ["api.vrchat.cloud", "pipeline.vrchat.cloud"];
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pin {
    pub key: [u8; 65],
    pub from: u64,
    pub until: u64,
}

#[derive(Debug)]
enum Curve {
    P256,
    P384,
}
impl SignatureVerificationAlgorithm for Curve {
    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        match self {
            Self::P256 => alg_id::ECDSA_P256,
            Self::P384 => alg_id::ECDSA_P384,
        }
    }
    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        match self {
            Self::P256 => alg_id::ECDSA_SHA256,
            Self::P384 => alg_id::ECDSA_SHA384,
        }
    }
    fn verify_signature(&self, key: &[u8], msg: &[u8], sig: &[u8]) -> Result<(), InvalidSignature> {
        if key.first() != Some(&4) {
            return Err(InvalidSignature);
        }
        match self {
            Self::P256 => p256::ecdsa::VerifyingKey::from_sec1_bytes(key)
                .and_then(|k| k.verify(msg, &p256::ecdsa::Signature::from_der(sig)?)),
            Self::P384 => p384::ecdsa::VerifyingKey::from_sec1_bytes(key)
                .and_then(|k| k.verify(msg, &p384::ecdsa::Signature::from_der(sig)?)),
        }
        .map_err(|_| InvalidSignature)
    }
}

fn epoch(t: Time) -> u64 {
    match t {
        Time::UtcTime(t) => t.to_unix_duration(),
        Time::GeneralTime(t) => t.to_unix_duration(),
    }
    .as_secs()
}

#[inline(never)]
fn validate(
    host: &str,
    now: u64,
    leaf: &[u8],
    chain: &[CertificateDer<'_>],
) -> Result<Pin, TlsError> {
    let err = TlsError::InvalidCertificate;
    if !HOSTS.contains(&host) {
        return Err(err);
    }
    let root = CertificateDer::from(ROOT);
    let anchor = webpki::anchor_from_trusted_cert(&root).map_err(|_| err)?;
    let cert = CertificateDer::from(leaf);
    let end = webpki::EndEntityCert::try_from(&cert).map_err(|_| err)?;
    let time = UnixTime::since_unix_epoch(Duration::from_secs(now));
    let anchors = [anchor];
    let path = end
        .verify_for_usage(
            &[&Curve::P256, &Curve::P384],
            &anchors,
            chain,
            time,
            webpki::KeyUsage::server_auth(),
            None,
            None,
        )
        .map_err(|_| err)?;
    end.verify_is_valid_for_subject_name(&ServerName::try_from(host).map_err(|_| err)?)
        .map_err(|_| err)?;
    let tbs = DecodedCertificate::from_der(leaf)
        .map_err(|_| err)?
        .tbs_certificate;
    let spki = tbs.subject_public_key_info;
    let key: [u8; 65] = spki
        .public_key
        .as_bytes()
        .ok_or(err)?
        .try_into()
        .map_err(|_| err)?;
    if key[0] != 4
        || spki.algorithm.oid != der::asn1::ObjectIdentifier::new_unwrap("1.2.840.10045.2.1")
        || spki
            .algorithm
            .parameters
            .and_then(|p| p.decode_as::<der::asn1::ObjectIdentifier>().ok())
            != Some(der::asn1::ObjectIdentifier::new_unwrap(
                "1.2.840.10045.3.1.7",
            ))
    {
        return Err(err);
    }
    let mut pin = Pin {
        key,
        from: epoch(tbs.validity.not_before),
        until: epoch(tbs.validity.not_after),
    };
    for item in path.intermediate_certificates() {
        let dates = DecodedCertificate::from_der(item.der().as_ref())
            .map_err(|_| err)?
            .tbs_certificate
            .validity;
        pin.until = pin.until.min(epoch(dates.not_after));
        pin.from = pin.from.max(epoch(dates.not_before));
    }
    Ok(pin)
}

pub struct Renewal<'a, R> {
    pub rng: R,
    pub verifier: Chain<'a>,
}
impl<R: CryptoRngCore> CryptoProvider for Renewal<'_, R> {
    type CipherSuite = Aes128GcmSha256;
    type Signature = [u8; 0];
    fn rng(&mut self) -> impl CryptoRngCore {
        &mut self.rng
    }
    fn verifier(&mut self) -> Result<&mut impl TlsVerifier<Self::CipherSuite>, TlsError> {
        Ok(&mut self.verifier)
    }
}

pub struct Chain<'a> {
    host: &'static str,
    now: u64,
    pin: Option<Pin>,
    output: &'a mut Option<Pin>,
    store: &'a mut [u8],
    signature: CertVerifier<Aes128GcmSha256, NoClock, 0>,
}
impl<'a> Chain<'a> {
    pub fn new(
        host: &'static str,
        now: u64,
        output: &'a mut Option<Pin>,
        store: &'a mut [u8],
    ) -> Self {
        *output = None;
        Self {
            host,
            now,
            pin: None,
            output,
            store,
            signature: CertVerifier::new(),
        }
    }
}
impl TlsVerifier<Aes128GcmSha256> for Chain<'_> {
    fn set_hostname_verification(&mut self, host: &str) -> Result<(), TlsError> {
        if host != self.host {
            return Err(TlsError::InvalidCertificate);
        }
        Ok(())
    }
    #[inline(never)]
    fn verify_certificate(
        &mut self,
        hash: &Sha256,
        _: &Option<Certificate>,
        cert: CertificateRef,
    ) -> Result<(), TlsError> {
        let Some((CertificateEntryRef::X509(leaf), rest)) = cert.entries().split_first() else {
            return Err(TlsError::InvalidCertificate);
        };
        let mut chain = [const { CertificateDer::from_slice(&[]) }; 6];
        if rest.len() > chain.len() {
            return Err(TlsError::InvalidCertificate);
        }
        for (out, item) in chain.iter_mut().zip(rest) {
            let CertificateEntryRef::X509(bytes) = item else {
                return Err(TlsError::InvalidCertificate);
            };
            *out = CertificateDer::from(*bytes);
        }
        let pin = validate(self.host, self.now, leaf, &chain[..rest.len()])?;
        let mut cursor = 0;
        for entry in cert.entries() {
            let CertificateEntryRef::X509(bytes) = entry else {
                return Err(TlsError::InvalidCertificate);
            };
            let size = u16::try_from(bytes.len()).map_err(|_| TlsError::InsufficientSpace)?;
            let next = cursor + 2 + bytes.len();
            if next > self.store.len() {
                return Err(TlsError::InsufficientSpace);
            }
            self.store[cursor..cursor + 2].copy_from_slice(&size.to_le_bytes());
            self.store[cursor + 2..next].copy_from_slice(bytes);
            cursor = next;
        }
        self.store[cursor..].fill(0);
        self.signature
            .verify_certificate(hash, &Some(Certificate::X509(&pin.key)), cert)?;
        self.pin = Some(pin);
        Ok(())
    }
    fn verify_signature(&mut self, verify: CertificateVerifyRef) -> Result<(), TlsError> {
        self.signature.verify_signature(verify)?;
        *self.output = self.pin.take();
        Ok(())
    }
}

/// Two fixed slots containing little-endian u16-length-prefixed DER chains.
/// These bytes confer no trust. Revalidate every certificate at each boot.
pub const SLOT: usize = 6144;
pub const LEN: usize = 4 + SLOT * 2 + 4;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cache(pub [Pin; 2]);
impl Cache {
    pub fn expiry(&self) -> u64 {
        self.0[0].until.min(self.0[1].until)
    }
    pub fn valid(&self, now: u64) -> bool {
        self.0.iter().all(|p| p.from <= now && now < p.until)
    }
    pub fn load(data: &[u8], now: u64) -> Result<Self, TlsError> {
        if data.len() != LEN
            || &data[..4] != b"VCA1"
            || data[LEN - 4..] != crc(&data[..LEN - 4]).to_le_bytes()
        {
            return Err(TlsError::DecodeError);
        }
        let pins = Self([
            decode(HOSTS[0], now, &data[4..4 + SLOT])?,
            decode(HOSTS[1], now, &data[4 + SLOT..LEN - 4])?,
        ]);
        if !pins.valid(now) {
            return Err(TlsError::InvalidCertificate);
        }
        Ok(pins)
    }
}
pub fn seal(data: &mut [u8; LEN]) {
    data[..4].copy_from_slice(b"VCA1");
    let check = crc(&data[..LEN - 4]);
    data[LEN - 4..].copy_from_slice(&check.to_le_bytes());
}
fn crc(data: &[u8]) -> u32 {
    let mut v = !0u32;
    for b in data {
        v ^= *b as u32;
        for _ in 0..8 {
            v = (v >> 1) ^ ((0u32.wrapping_sub(v & 1)) & 0xedb88320);
        }
    }
    !v
}
#[inline(never)]
fn decode(host: &str, now: u64, mut buf: &[u8]) -> Result<Pin, TlsError> {
    let mut entries = [const { CertificateDer::from_slice(&[]) }; 7];
    let mut n = 0;
    while buf.len() >= 2 {
        let size = u16::from_le_bytes([buf[0], buf[1]]) as usize;
        if size == 0 {
            break;
        }
        if n == entries.len() || size > buf.len() - 2 {
            return Err(TlsError::DecodeError);
        }
        entries[n] = CertificateDer::from(&buf[2..2 + size]);
        n += 1;
        buf = &buf[2 + size..];
    }
    if n == 0 || buf.iter().any(|&v| v != 0) {
        return Err(TlsError::DecodeError);
    }
    validate(host, now, entries[0].as_ref(), &entries[1..n])
}
