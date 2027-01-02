/// The ports that games are at: none that browsers refuse, nor that systems give out by themselves.
const PORTS: std::ops::Range<u16> = 20_000..30_000;

/// Where a game is, which is where the browser keeps its saves: always the same for the same game, and
/// never for another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    id: String,
    port: u16,
}

impl Address {
    /// That of the game that `hash` stands for, a SHA-256.
    ///
    /// It must not change between versions of this crate, or saves are lost.
    pub fn of(hash: &[u8; 32]) -> Self {
        Self {
            id: hash[..16].iter().map(|b| format!("{b:02x}")).collect(),
            port: PORTS.start
                + u16::from_be_bytes([hash[16], hash[17]]) % (PORTS.end - PORTS.start),
        }
    }

    /// What tells the game from all others in its address, for a directory of its own as well.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The name and the port, as they are in the address.
    pub fn host(&self) -> String {
        format!("{}.localhost:{}", self.id, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Others would lose the saves that players have.
    #[test]
    fn games_keep_their_addresses() {
        let mut hash = [0; 32];
        hash[0] = 0x17;
        hash[15] = 0x0a;
        // 0xe27f is 57983.
        hash[16] = 0xe2;
        hash[17] = 0x7f;
        let address = Address::of(&hash);
        assert_eq!(
            address.host(),
            "1700000000000000000000000000000a.localhost:27983"
        );
        assert_eq!(address.id(), "1700000000000000000000000000000a");
        assert_eq!(address.port(), 27_983);
    }

    #[test]
    fn ports_are_in_their_range() {
        for (high, low) in [(0, 0), (0x27, 0x0f), (0x27, 0x10), (0xff, 0xff)] {
            let mut hash = [0; 32];
            hash[16] = high;
            hash[17] = low;
            assert!(PORTS.contains(&Address::of(&hash).port()));
        }
    }
}
