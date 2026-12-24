//! The PIF: 64 bytes of memory whose contents are commands to the four controllers and the cartridge's EEPROM,
//! answered in place.

/// A controller's buttons (as the console sends them) and stick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    pub buttons: u16,
    pub across: i8,
    pub up: i8,
}

pub struct Pif {
    pub ram: [u8; 64],
    /// The four controllers; None: nothing is plugged in there. None has a pack.
    pub pads: [Option<Pad>; 4],
    /// The cartridge's 4 Kbit.
    pub eeprom: Vec<u8>,
}

impl Pif {
    pub fn new(eeprom: Vec<u8>) -> Self {
        assert_eq!(eeprom.len(), 0x200, "the game's EEPROM has 4 Kbit");
        Pif { ram: [0; 64], pads: [Some(Pad::default()), None, None, None], eeprom }
    }

    pub fn word(&self, at: usize) -> u32 {
        u32::from_be_bytes(self.ram[at..at + 4].try_into().unwrap())
    }

    pub fn set_word(&mut self, at: usize, v: u32) {
        self.ram[at..at + 4].copy_from_slice(&v.to_be_bytes());
    }

    /// Goes through the commands and puts the answers in.
    pub fn answer(&mut self) {
        let (mut at, mut channel) = (0, 0);
        // (The last byte is the PIF's own.)
        while at < 63 {
            match self.ram[at] {
                // Nothing for this channel; a byte that does nothing; the end.
                0 => (at, channel) = (at + 1, channel + 1),
                0xFD => (at, channel) = (at + 1, channel + 1),
                0xFF => at += 1,
                0xFE => break,
                sent => {
                    let (sent, back) = (usize::from(sent & 0x3F), usize::from(self.ram[at + 1] & 0x3F));
                    let (command, reply) = (at + 2, at + 2 + sent);
                    if reply + back > 63 {
                        break;
                    }
                    let asked = self.ram[command..reply].to_vec();
                    self.ram[at + 1] &= 0x3F;
                    match self.device(channel, &asked, back) {
                        Some(bytes) => self.ram[reply..reply + back].copy_from_slice(&bytes),
                        // Nobody there.
                        None => self.ram[at + 1] |= 0x80,
                    }
                    (at, channel) = (reply + back, channel + 1);
                }
            }
        }
        self.ram[63] = 0;
    }

    fn device(&mut self, channel: usize, asked: &[u8], back: usize) -> Option<Vec<u8>> {
        let mut out = match (channel, asked[0]) {
            (0..=3, command) => {
                let pad = self.pads[channel]?;
                match command {
                    // What it is: a controller, without a pack.
                    0 | 0xFF => vec![5, 0, 0],
                    1 => vec![(pad.buttons >> 8) as u8, pad.buttons as u8, pad.across as u8, pad.up as u8],
                    // Reading or writing the pack there isn't: the checksum of 32 zeros, turned over, is how it says so.
                    2 => [vec![0; 32], vec![0xFF]].concat(),
                    3 => vec![0xFF],
                    _ => return None,
                }
            }
            (4, 0 | 0xFF) => vec![0, 0x80, 0],
            (4, 4) => self.eeprom[8 * usize::from(asked[1] & 63)..][..8].to_vec(),
            (4, 5) => {
                self.eeprom[8 * usize::from(asked[1] & 63)..][..8].copy_from_slice(&asked[2..10]);
                vec![0]
            }
            _ => return None,
        };
        out.resize(back, 0);
        Some(out)
    }
}
