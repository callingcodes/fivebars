use super::Seconds;

/// Picks which of a host's resolved addresses to ping.
///
/// Starts with the resolver's first choice. Moves on when a send fails, or when the current address
/// has left a ping unanswered for `deadline` seconds, so a slow but working address is kept. A reply
/// is credited to the address its ping was sent to: if that is not the current one, pinging returns
/// to it.
#[derive(Debug, Clone, PartialEq)]
pub struct AddressSelector {
    pub deadline: Seconds,
    count: usize,
    index: usize,
    waiting_since: Option<Seconds>,
}

impl AddressSelector {
    pub fn new(count: usize, deadline: Seconds) -> Self {
        AddressSelector { deadline, count, index: 0, waiting_since: None }
    }

    pub fn index(&self) -> usize {
        self.index
    }

    /// Records a ping sent to the current address. Returns true when the next one goes elsewhere.
    pub fn sent(&mut self, now: Seconds) -> bool {
        let since = *self.waiting_since.get_or_insert(now);
        now - since >= self.deadline && self.rotate_to_next()
    }

    pub fn send_failed(&mut self) -> bool {
        self.rotate_to_next()
    }

    /// Records a reply from address `answered`. Returns true when that switched the current address.
    pub fn replied(&mut self, answered: usize) -> bool {
        if answered == self.index {
            self.waiting_since = None;
            return false;
        }
        answered < self.count && self.rotate(answered)
    }

    fn rotate_to_next(&mut self) -> bool {
        self.rotate((self.index + 1) % self.count.max(1))
    }

    fn rotate(&mut self, next: usize) -> bool {
        self.waiting_since = None;
        if self.count <= 1 || next == self.index {
            return false;
        }
        self.index = next;
        true
    }
}
