use rcgen::{CertifiedKey, KeyPair, generate_simple_self_signed};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::{
    env, fs,
    io::{self, Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const CODE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CODE_LENGTH: usize = 24;
const EXPORTER_LABEL: &[u8] = b"EXPORTER-Channel-Binding";
const SERVER_LABEL: &[u8] = b"EsTab Wi-Fi v1 server";
const CLIENT_LABEL: &[u8] = b"EsTab Wi-Fi v1 client";
const PAIRING_TIMEOUT: Duration = Duration::from_secs(6);
pub const READY: u8 = 1;
pub const BUSY: u8 = 2;
pub const HEARTBEAT_ACK: u8 = b'H';

pub struct WifiPairing {
    config: Arc<ServerConfig>,
    key: hmac::Key,
    credential: String,
    pin: pin::PairingPin,
}

impl WifiPairing {
    pub fn load() -> io::Result<(Self, String)> {
        let data = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("无法定位本机的应用数据目录"))?;
        let code = load_code(&data.join("EsTab").join("wifi-pairing.txt"))?;
        let pair =
            generate_simple_self_signed(vec!["estab.local".into()]).map_err(io::Error::other)?;
        let pairing = Self::new(&code, pair)?;
        let display = pairing.pin.digits().to_owned();
        Ok((pairing, display))
    }

    fn new(code: &str, pair: CertifiedKey<KeyPair>) -> io::Result<Self> {
        let mut config =
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .map_err(io::Error::other)?
                .with_no_client_auth()
                .with_single_cert(vec![pair.cert.der().clone()], pair.signing_key.into())
                .map_err(io::Error::other)?;
        config.send_tls13_tickets = 0;
        Ok(Self {
            config: Arc::new(config),
            key: hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes()),
            credential: code.to_owned(),
            pin: pin::PairingPin::new()?,
        })
    }

    pub(crate) fn pin_code(&self) -> &str {
        self.pin.digits()
    }

    pub(crate) fn refresh_pin(&mut self) -> io::Result<()> {
        self.pin = pin::PairingPin::new()?;
        Ok(())
    }

    pub fn authenticate(
        &mut self,
        socket: TcpStream,
        session_timeout: Duration,
    ) -> io::Result<(WifiStream, bool)> {
        socket.set_nodelay(true)?;
        let connection =
            ServerConnection::new(Arc::clone(&self.config)).map_err(io::Error::other)?;
        let mut stream = StreamOwned::new(
            connection,
            PairingSocket {
                socket,
                deadline: Some(Instant::now() + PAIRING_TIMEOUT),
            },
        );
        stream.conn.complete_io(&mut stream.sock)?;
        let channel = stream
            .conn
            .export_keying_material([0; 32], EXPORTER_LABEL, Some(&[]))
            .map_err(io::Error::other)?;

        // The proofs belong to this TLS connection and have separate client/server roles.
        let proof = hmac::sign(&self.key, &proof_input(SERVER_LABEL, &channel));
        stream.write_all(proof.as_ref())?;
        stream.flush()?;
        let mut reply = [0; 32];
        stream.read_exact(&mut reply)?;
        let first_pairing = reply == pin::REQUEST;
        if first_pairing {
            self.pin.confirm(&mut stream, &channel)?;
        } else {
            hmac::verify(&self.key, &proof_input(CLIENT_LABEL, &channel), &reply).map_err(
                |_| io::Error::new(io::ErrorKind::PermissionDenied, "Wi-Fi 重连凭据不匹配"),
            )?;
        }
        stream.sock.socket.set_read_timeout(Some(session_timeout))?;
        stream
            .sock
            .socket
            .set_write_timeout(Some(session_timeout))?;
        stream.sock.deadline = None;
        Ok((stream, first_pairing))
    }

    pub fn finish(&mut self, stream: &mut WifiStream, first_pairing: bool) -> io::Result<()> {
        stream.write_all(&[READY])?;
        if first_pairing {
            stream.write_all(self.credential.as_bytes())?;
        }
        stream.flush()?;
        if first_pairing {
            self.pin.consume();
        }
        Ok(())
    }
}

fn proof_input(label: &[u8], channel: &[u8; 32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(label.len() + channel.len());
    bytes.extend_from_slice(label);
    bytes.extend_from_slice(channel);
    bytes
}

fn load_code(path: &Path) -> io::Result<String> {
    let code = match fs::read_to_string(path) {
        Ok(saved) => saved,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut bytes = [0; CODE_LENGTH];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| io::Error::other("无法生成安全的 Wi-Fi 重连凭据"))?;
            let code: String = bytes
                .iter()
                .map(|&byte| char::from(CODE_ALPHABET[usize::from(byte & 31)]))
                .collect();
            let parent = path
                .parent()
                .expect("pairing code is inside an app data directory");
            fs::create_dir_all(parent)?;
            let mut pending = tempfile::NamedTempFile::new_in(parent)?;
            writeln!(pending, "{code}")?;
            match pending.persist_noclobber(path) {
                Ok(_) => code,
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    fs::read_to_string(path)?
                }
                Err(error) => return Err(error.error),
            }
        }
        Err(error) => return Err(error),
    };
    let code = code.trim();
    if code.len() != CODE_LENGTH || !code.bytes().all(|byte| CODE_ALPHABET.contains(&byte)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "本机 Wi-Fi 配对文件格式不正确",
        ));
    }
    Ok(code.to_owned())
}

pub type WifiStream = StreamOwned<ServerConnection, PairingSocket>;

pub struct PairingSocket {
    socket: TcpStream,
    deadline: Option<Instant>,
}

impl PairingSocket {
    fn remaining(&self) -> io::Result<Option<Duration>> {
        self.deadline
            .map(|deadline| {
                deadline
                    .checked_duration_since(Instant::now())
                    .filter(|duration| !duration.is_zero())
                    .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Wi-Fi 配对超时"))
            })
            .transpose()
    }
}

impl Read for PairingSocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(timeout) = self.remaining()? {
            self.socket.set_read_timeout(Some(timeout))?;
        }
        self.socket.read(buf)
    }
}

impl Write for PairingSocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(timeout) = self.remaining()? {
            self.socket.set_write_timeout(Some(timeout))?;
        }
        self.socket.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        profile::{ProfileStore, Profiles},
        receiver::Receiver,
    };
    use estab_protocol::{PRIMARY, Packet, Sample, Surface};
    use rustls::{ClientConfig, ClientConnection, RootCertStore};
    use std::{net::TcpListener, sync::mpsc, thread};

    const CODE: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

    fn pairing_fixture() -> (WifiPairing, Arc<ClientConfig>) {
        let pair = generate_simple_self_signed(vec!["estab.local".into()]).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(pair.cert.der().clone()).unwrap();
        let config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
        (WifiPairing::new(CODE, pair).unwrap(), Arc::new(config))
    }

    fn connect_client(
        socket: TcpStream,
        config: &Arc<ClientConfig>,
    ) -> (StreamOwned<ClientConnection, TcpStream>, [u8; 32]) {
        socket
            .set_read_timeout(Some(Duration::from_secs(7)))
            .unwrap();
        let connection =
            ClientConnection::new(Arc::clone(config), "estab.local".try_into().unwrap()).unwrap();
        let mut client = StreamOwned::new(connection, socket);
        client.conn.complete_io(&mut client.sock).unwrap();
        let channel = client
            .conn
            .export_keying_material([0; 32], EXPORTER_LABEL, Some(&[]))
            .unwrap();
        (client, channel)
    }

    fn pair_client(
        socket: TcpStream,
        config: &Arc<ClientConfig>,
    ) -> (StreamOwned<ClientConnection, TcpStream>, [u8; 32]) {
        let (mut client, channel) = connect_client(socket, config);
        let mut proof = [0; 32];
        client.read_exact(&mut proof).unwrap();
        let key = hmac::Key::new(hmac::HMAC_SHA256, CODE.as_bytes());
        hmac::verify(&key, &proof_input(SERVER_LABEL, &channel), &proof).unwrap();
        proof.copy_from_slice(hmac::sign(&key, &proof_input(CLIENT_LABEL, &channel)).as_ref());
        (client, proof)
    }

    #[test]
    fn reuses_a_persisted_pairing_code() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("EsTab").join("wifi-pairing.txt");
        assert_eq!(load_code(&path).unwrap(), load_code(&path).unwrap());
        fs::write(&path, "broken").unwrap();
        assert_eq!(
            load_code(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn accepts_only_a_correct_client_proof_on_this_tls_connection() {
        let (mut server, config) = pairing_fixture();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let serving = scope.spawn(|| {
                let (socket, _) = listener.accept().unwrap();
                let (mut session, first) =
                    server.authenticate(socket, Duration::from_secs(2)).unwrap();
                assert!(!first);
                server.finish(&mut session, first).unwrap();

                let (socket, _) = listener.accept().unwrap();
                let error = server
                    .authenticate(socket, Duration::from_secs(2))
                    .err()
                    .unwrap();
                assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            });
            let mut previous_reply = [0; 32];
            for attempt in 0..2 {
                let socket = TcpStream::connect(address).unwrap();
                let (mut client, proof) = pair_client(socket, &config);
                if attempt == 0 {
                    previous_reply = proof;
                }
                client.write_all(&previous_reply).unwrap();
                client.flush().unwrap();
                let mut status = [0; 1];
                if attempt == 0 {
                    client.read_exact(&mut status).unwrap();
                    assert_eq!(status, [READY]);
                } else {
                    assert!(client.read_exact(&mut status).is_err());
                }
            }
            serving.join().unwrap();
        });
    }

    #[test]
    fn accepts_a_six_digit_pin_with_leading_zero_and_rejects_wrong_pin() {
        const VALID_PIN: &str = "001234";
        for entered in [VALID_PIN, "001235"] {
            let (mut pairing, config) = pairing_fixture();
            pairing.pin = pin::fixed_pin(VALID_PIN);
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let client_socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (host_socket, _) = listener.accept().unwrap();
            thread::scope(|scope| {
                let host = scope.spawn(|| {
                    let (mut stream, first) =
                        pairing.authenticate(host_socket, Duration::from_secs(2))?;
                    assert!(first);
                    pairing.finish(&mut stream, first)
                });
                let (mut client, channel) = connect_client(client_socket, &config);
                let mut reconnect_proof = [0; 32];
                client.read_exact(&mut reconnect_proof).unwrap();
                client.write_all(&pin::REQUEST).unwrap();
                client.flush().unwrap();
                let result = pin::answer(&mut client, entered, &channel);
                if entered == VALID_PIN {
                    result.unwrap();
                    let mut status = [0; 1];
                    client.read_exact(&mut status).unwrap();
                    assert_eq!(status, [READY]);
                    let mut credential = [0; CODE_LENGTH];
                    client.read_exact(&mut credential).unwrap();
                    assert_eq!(credential, CODE.as_bytes());
                    host.join().unwrap().unwrap();
                } else {
                    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
                    drop(client);
                    assert!(host.join().unwrap().is_err());
                }
            });
        }
    }

    #[test]
    fn reconnects_after_a_wifi_stroke_times_out_when_windows_initiates_tcp() {
        let (mut pairing, config) = pairing_fixture();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (events, _notices) = mpsc::channel();
        let receiver = Receiver::new(
            Arc::new(ProfileStore::new(Profiles::load(None).unwrap())),
            true,
            events,
            Default::default(),
        );
        for cut_during_stroke in [true, false] {
            let windows = TcpStream::connect(address).unwrap();
            let (tablet, _) = listener.accept().unwrap();
            thread::scope(|scope| {
                let pc = scope.spawn(|| receiver.receive_wifi(windows, &mut pairing));
                let (mut client, proof) = pair_client(tablet, &config);
                client.write_all(&proof).unwrap();
                client.flush().unwrap();
                let mut status = [0; 1];
                client.read_exact(&mut status).unwrap();
                assert_eq!(status, [READY]);
                client
                    .write_all(
                        &Surface {
                            width: 2506,
                            height: 1409,
                        }
                        .encode(),
                    )
                    .unwrap();
                client.write_all(&Packet::Heartbeat.encode()).unwrap();
                let stroke = Packet::Sample(Sample {
                    in_range: true,
                    contact: true,
                    pressure: 12000,
                    buttons: PRIMARY,
                    ..Sample::default()
                });
                client.write_all(&stroke.encode()).unwrap();
                client.flush().unwrap();
                client.read_exact(&mut status).unwrap();
                assert_eq!(status, [HEARTBEAT_ACK]);
                assert!(receiver.claim().is_err());
                if cut_during_stroke {
                    // The tablet remains connected but sends no more packets.
                    let error = pc.join().unwrap().unwrap_err();
                    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
                } else {
                    client.conn.send_close_notify();
                    client.flush().unwrap();
                    pc.join().unwrap().unwrap();
                }
                assert!(receiver.claim().is_ok());
            });
        }
    }
}
mod pin;
