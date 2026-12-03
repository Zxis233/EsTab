use super::{READY, proof_input};
use ring::{
    digest::{SHA256, digest},
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use sha2::Sha256;
use srp::{ClientG2048, ServerG2048};
use std::{
    io::{self, Read, Write},
    time::{Duration, Instant},
};

pub(super) const REQUEST: [u8; 32] = *b"ESTAB-PIN-v1\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
const SERVER_LABEL: &[u8] = b"EsTab Wi-Fi PIN v1 server";
const CLIENT_LABEL: &[u8] = b"EsTab Wi-Fi PIN v1 client";
const IDENTITY: &[u8] = b"EsTab";
const PIN_RANGE: u32 = 1_000_000;
const PIN_LIFETIME: Duration = Duration::from_secs(600);
const PIN_TRIES: u8 = 5;
const MIN_INTERVAL: Duration = Duration::from_secs(1);
const REFRESHED: u8 = 2;
const TOO_SOON: u8 = 3;

pub(super) struct PairingPin {
    digits: String,
    expires: Instant,
    tries_left: u8,
    next_attempt: Instant,
}

impl PairingPin {
    pub(super) fn new() -> io::Result<Self> {
        let rng = SystemRandom::new();
        loop {
            let value = u32::from_le_bytes(random_bytes(&rng)?);
            // Rejection sampling keeps all six-digit combinations equally likely.
            if value < (u32::MAX / PIN_RANGE) * PIN_RANGE {
                return Ok(Self::with_digits(format!("{:06}", value % PIN_RANGE)));
            }
        }
    }

    fn with_digits(digits: String) -> Self {
        let now = Instant::now();
        Self {
            digits,
            expires: now + PIN_LIFETIME,
            tries_left: PIN_TRIES,
            next_attempt: now,
        }
    }

    pub(super) fn digits(&self) -> &str {
        &self.digits
    }

    pub(super) fn consume(&mut self) {
        self.tries_left = 0;
    }

    pub(super) fn confirm(
        &mut self,
        stream: &mut (impl Read + Write),
        channel: &[u8; 32],
    ) -> io::Result<()> {
        let now = Instant::now();
        let rejection = if now >= self.expires || self.tries_left == 0 {
            *self = Self::new()?;
            println!("Wi-Fi 配对 PIN {}", self.digits());
            Some((REFRESHED, "配对 PIN 已更新"))
        } else if now < self.next_attempt {
            Some((TOO_SOON, "请稍候再尝试配对"))
        } else {
            None
        };
        if let Some((status, message)) = rejection {
            stream.write_all(&[status])?;
            stream.flush()?;
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, message));
        }
        self.tries_left -= 1;
        self.next_attempt = now + MIN_INTERVAL;
        stream.write_all(&[READY])?;

        let rng = SystemRandom::new();
        let salt: [u8; 16] = random_bytes(&rng)?;
        let private: [u8; 32] = random_bytes(&rng)?;
        let verifier =
            ClientG2048::<Sha256>::new().compute_verifier(IDENTITY, self.digits.as_bytes(), &salt);
        let server = ServerG2048::<Sha256>::new();
        let public = padded(&server.compute_public_ephemeral(&private, &verifier))?;
        stream.write_all(&salt)?;
        stream.write_all(&public)?;
        stream.flush()?;

        let mut client_public = [0; 256];
        stream.read_exact(&mut client_public)?;
        let result = server
            .process_reply(IDENTITY, &salt, &private, &verifier, &client_public)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "无效的 PIN 配对公值"))?;
        let key = session_key(result.key())?;
        let proof = hmac::sign(&key, &proof_input(SERVER_LABEL, channel));
        stream.write_all(proof.as_ref())?;
        stream.flush()?;
        let mut reply = [0; 32];
        stream.read_exact(&mut reply)?;
        hmac::verify(&key, &proof_input(CLIENT_LABEL, channel), &reply)
            .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "Wi-Fi PIN 不匹配"))
    }
}

fn random_bytes<const COUNT: usize>(rng: &SystemRandom) -> io::Result<[u8; COUNT]> {
    let mut bytes = [0; COUNT];
    rng.fill(&mut bytes)
        .map_err(|_| io::Error::other("无法生成 Wi-Fi 配对随机数"))?;
    Ok(bytes)
}

fn padded(bytes: &[u8]) -> io::Result<[u8; 256]> {
    let start = 256usize
        .checked_sub(bytes.len())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "无效的 PIN 配对数值"))?;
    let mut result = [0; 256];
    result[start..].copy_from_slice(bytes);
    Ok(result)
}

fn session_key(secret: &[u8]) -> io::Result<hmac::Key> {
    let hash = digest(&SHA256, &padded(secret)?);
    Ok(hmac::Key::new(hmac::HMAC_SHA256, hash.as_ref()))
}

#[cfg(test)]
pub(super) fn fixed_pin(digits: &str) -> PairingPin {
    PairingPin::with_digits(digits.to_owned())
}

#[cfg(test)]
pub(super) fn answer(
    stream: &mut (impl Read + Write),
    digits: &str,
    channel: &[u8; 32],
) -> io::Result<()> {
    let mut ready = [0; 1];
    stream.read_exact(&mut ready)?;
    if ready != [READY] {
        return Err(io::Error::other("PIN not ready"));
    }
    let mut salt = [0; 16];
    let mut public = [0; 256];
    stream.read_exact(&mut salt)?;
    stream.read_exact(&mut public)?;
    let client = ClientG2048::<Sha256>::new();
    let a = random_bytes::<32>(&SystemRandom::new())?;
    let a_public = padded(&client.compute_public_ephemeral(&a))?;
    stream.write_all(&a_public)?;
    stream.flush()?;
    let result = client
        .process_reply(&a, IDENTITY, digits.as_bytes(), &salt, &public)
        .map_err(|_| io::Error::other("invalid public value"))?;
    let key = session_key(result.key())?;
    let mut server_proof = [0; 32];
    stream.read_exact(&mut server_proof)?;
    hmac::verify(&key, &proof_input(SERVER_LABEL, channel), &server_proof)
        .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "wrong PIN"))?;
    stream.write_all(hmac::sign(&key, &proof_input(CLIENT_LABEL, channel)).as_ref())?;
    stream.flush()
}
