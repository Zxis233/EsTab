mod pen;

pub use pen::{PenFrame, PenState, Phase, Tool};

use std::io::{self, Read};

const MAGIC: [u8; 4] = *b"EST\x01";
const IN_RANGE: u8 = 1;
const CONTACT: u8 = 2;
pub const PRIMARY: u8 = 4;
pub const SECONDARY: u8 = 8;
const BUTTONS: u8 = PRIMARY | SECONDARY;
const FLAGS: u8 = IN_RANGE | CONTACT | BUTTONS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Surface {
    pub width: u16,
    pub height: u16,
}

impl Surface {
    pub fn read(reader: &mut impl Read) -> io::Result<Self> {
        let mut bytes = [0; 8];
        reader.read_exact(&mut bytes)?;
        let dimensions = Self {
            width: word(&bytes[4..6]),
            height: word(&bytes[6..8]),
        };
        if bytes[..4] != MAGIC || dimensions.width < 2 || dimensions.height < 2 {
            return Err(invalid("invalid EsTab header or drawing surface"));
        }
        Ok(dimensions)
    }

    pub fn encode(self) -> [u8; 8] {
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&MAGIC);
        bytes[4..6].copy_from_slice(&self.width.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.height.to_le_bytes());
        bytes
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sample {
    pub x: u16,
    pub y: u16,
    pub pressure: u16,
    pub in_range: bool,
    pub contact: bool,
    pub buttons: u8,
    pub time_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Packet {
    Sample(Sample),
    Heartbeat,
}

impl Packet {
    pub fn read(reader: &mut impl Read) -> io::Result<Self> {
        let mut bytes = [0; 16];
        reader.read_exact(&mut bytes)?;
        let flags = bytes[1];
        match bytes[0] {
            0 if flags & !FLAGS == 0 && (flags & CONTACT == 0 || flags & IN_RANGE != 0) => {
                Ok(Self::Sample(Sample {
                    in_range: flags & IN_RANGE != 0,
                    contact: flags & CONTACT != 0,
                    buttons: flags & BUTTONS,
                    x: word(&bytes[2..4]),
                    y: word(&bytes[4..6]),
                    pressure: word(&bytes[6..8]),
                    time_ms: u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
                }))
            }
            1 if bytes[1..].iter().all(|&byte| byte == 0) => Ok(Self::Heartbeat),
            _ => Err(invalid("invalid EsTab packet")),
        }
    }

    pub fn encode(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        match self {
            Self::Sample(sample) => {
                bytes[1] = sample.buttons & BUTTONS;
                if sample.in_range {
                    bytes[1] |= IN_RANGE;
                }
                if sample.contact {
                    bytes[1] |= CONTACT;
                }
                bytes[2..4].copy_from_slice(&sample.x.to_le_bytes());
                bytes[4..6].copy_from_slice(&sample.y.to_le_bytes());
                bytes[6..8].copy_from_slice(&sample.pressure.to_le_bytes());
                bytes[8..16].copy_from_slice(&sample.time_ms.to_le_bytes());
            }
            Self::Heartbeat => bytes[0] = 1,
        }
        bytes
    }
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes.try_into().unwrap())
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_header_and_android_wire_format() {
        let mut bytes = &[
            b'E', b'S', b'T', 1, 0x00, 0x0a, 0x40, 0x06, 0x00, 0x07, 0x34, 0x12, 0x78, 0x56, 0xbc,
            0x9a, 0x2a, 0, 0, 0, 0, 0, 0, 0,
        ][..];
        let surface = Surface::read(&mut bytes).unwrap();
        assert_eq!(
            surface,
            Surface {
                width: 2560,
                height: 1600
            }
        );
        let packet = Packet::read(&mut bytes).unwrap();
        assert_eq!(
            packet,
            Packet::Sample(Sample {
                x: 0x1234,
                y: 0x5678,
                pressure: 0x9abc,
                in_range: true,
                contact: true,
                buttons: PRIMARY,
                time_ms: 42,
            })
        );
        assert_eq!(
            packet.encode()[0..8],
            [0, 7, 0x34, 0x12, 0x78, 0x56, 0xbc, 0x9a]
        );
        assert!(bytes.is_empty());
    }

    #[test]
    fn validates_heartbeat_and_rejects_contact_out_of_range() {
        let heartbeat = Packet::Heartbeat.encode();
        assert_eq!(
            Packet::read(&mut &heartbeat[..]).unwrap(),
            Packet::Heartbeat
        );
        let malformed = Packet::Sample(Sample {
            contact: true,
            ..Sample::default()
        })
        .encode();
        assert_eq!(
            Packet::read(&mut &malformed[..]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
