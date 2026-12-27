//! Holding a 1793 client's gameplay messages until it can take them.
//!
//! The 2.12 client builds its replication pools lazily after GameInfo, and an
//! ObjectUpdate that arrives before they exist hangs it. It sends EnterGame
//! (`0007`) only once it holds GameState #0. So, by default
//! ([`Hold::GameStateThenEnter`]), every gameplay message for a 1793
//! recipient is held in order; after a delay from the first held message, one
//! update carrying every GameState #0 field is sent; everything held is released when
//! the client sends EnterGame. [`Hold::DelayAll`] releases everything after
//! the delay instead. A long queue drains within the bridge's reply bounds
//! over several replies and world frames. The DME-level messages
//! (ProtocolInfo, TimeResponse, GameInfo, the reservation response, PluginId)
//! are never held.
use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};

/// When held messages go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// After the delay, GameState #0 alone; the rest when the client sends
    /// EnterGame.
    GameStateThenEnter(Duration),
    /// Everything after the delay.
    DelayAll(Duration),
    /// Never held.
    Off,
}
/// The delay when none is configured.
pub const DEFAULT_DELAY: Duration = Duration::from_millis(1500);
impl Hold {
    /// `mode` is `gamestate-then-enter` (default), `delay-all` or `off`;
    /// `delay_ms` is 0..=120000 (default 1500).
    pub fn parse(mode: Option<&str>, delay_ms: Option<&str>) -> Result<Self, &'static str> {
        let delay = match delay_ms.map(str::trim).filter(|v| !v.is_empty()) {
            None => DEFAULT_DELAY,
            Some(ms) => ms
                .parse::<u64>()
                .ok()
                .filter(|ms| *ms <= 120_000)
                .map(Duration::from_millis)
                .ok_or("invalid_v212_snapshot_delay")?,
        };
        match mode.map(str::trim).unwrap_or("") {
            "" | "gamestate-then-enter" => Ok(Self::GameStateThenEnter(delay)),
            "delay-all" => Ok(Self::DelayAll(delay)),
            "off" => Ok(Self::Off),
            _ => Err("invalid_v212_snapshot_hold"),
        }
    }
    pub fn describe(self) -> String {
        match self {
            Self::GameStateThenEnter(delay) => {
                format!("gamestate-then-enter:{}ms", delay.as_millis())
            }
            Self::DelayAll(delay) => format!("delay-all:{}ms", delay.as_millis()),
            Self::Off => "off".into(),
        }
    }
    fn delay(self) -> Option<Duration> {
        match self {
            Self::GameStateThenEnter(delay) | Self::DelayAll(delay) => Some(delay),
            Self::Off => None,
        }
    }
}

/// Messages a held recipient still receives at once.
pub fn passes(message: &[u8]) -> bool {
    matches!(
        message.get(..2),
        Some([0x00, 0x02 | 0x03 | 0x05 | 0x0c | 0x11]) | Some([0x02, 0x0c])
    )
}

/// The most held messages one bridge reply may carry, and their bytes. They
/// keep every reply within Horizon's legacy bounds (128 messages, 24,000
/// payload bytes) together with what the engine already put in it.
pub const REPLY_MESSAGES: usize = 112;
pub const REPLY_BYTES: usize = 20_000;
/// The most messages held for one recipient. Beyond it the oldest are sent.
pub const MAX_HELD: usize = 4096;

#[derive(Debug)]
struct Recipient<T> {
    queue: VecDeque<(T, usize)>,
    first_held: Option<Duration>,
    /// The latest GameState update, sent once after the delay.
    preview: Option<(T, usize)>,
    preview_sent: bool,
    released: Option<&'static str>,
    released_noted: bool,
    /// The client sent EnterGame.
    entered: bool,
    /// Messages of deferred object types, sent only after EnterGame.
    deferred: VecDeque<(T, usize)>,
    deferred_noted: bool,
    /// When the client was first seen entered, for the deferred delay.
    entered_at: Option<Duration>,
    /// The deferred types were released: later ones go out at once.
    deferred_open: bool,
}
impl<T> Default for Recipient<T> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            first_held: None,
            preview: None,
            preview_sent: false,
            released: None,
            released_noted: false,
            entered: false,
            deferred: VecDeque::new(),
            deferred_noted: false,
            entered_at: None,
            deferred_open: false,
        }
    }
}

/// Per-recipient holds, keyed by reservation.
#[derive(Debug)]
pub struct Holds<T> {
    mode: Hold,
    recipients: BTreeMap<String, Recipient<T>>,
    /// How long after EnterGame the deferred types wait (0: at once).
    deferred_delay: Duration,
}

/// A stage a recipient reached in this call (`v212_snapshot_stage`).
#[derive(Debug, PartialEq, Eq)]
pub struct Stage {
    pub reservation_id: String,
    /// `gamestate_sent` or `released`.
    pub stage: &'static str,
    /// `delay`, `enter` or `queue_full`.
    pub trigger: &'static str,
    pub queued: usize,
}

impl<T> Holds<T> {
    pub fn new(mode: Hold) -> Self {
        Self {
            mode,
            recipients: BTreeMap::new(),
            deferred_delay: Duration::ZERO,
        }
    }
    /// The deferred object types wait this long after EnterGame (the 2.12
    /// test lever `MAG_GAMEPLAY_V212_DEFER_DELAY_MS`).
    pub fn with_deferred_delay(mut self, delay: Duration) -> Self {
        self.deferred_delay = delay;
        self
    }
    pub fn mode(&self) -> Hold {
        self.mode
    }
    /// Takes over the reservations of `old` that `keep` names, with their
    /// stage and what still waits for them. A new match starts new holds, but
    /// players on the results of the finished one send EnterGame once: most
    /// did so long ago, one that was still loading does it later.
    pub fn with_kept(mut self, old: Self, keep: impl Fn(&str) -> bool) -> Self {
        let kept = old.recipients.into_iter().filter(|(id, _)| keep(id));
        self.recipients.extend(kept);
        self
    }
    /// The reservations with an entry.
    #[cfg(test)]
    pub fn reservations(&self) -> Vec<&str> {
        self.recipients.keys().map(String::as_str).collect()
    }
    /// Forget a reservation (a new reserve or a release).
    pub fn forget(&mut self, reservation_id: &str) {
        self.recipients.remove(reservation_id);
    }
    /// Whether something for this reservation has not gone out yet.
    pub fn waits_for(&self, reservation_id: &str) -> bool {
        let recipient = self.recipients.get(reservation_id);
        recipient.is_some_and(|r| !r.queue.is_empty() || !r.deferred.is_empty())
    }
    /// The client entered the game.
    pub fn entered(&mut self, reservation_id: &str) {
        let recipient = self.recipients.entry(reservation_id.into()).or_default();
        recipient.entered = true;
        if matches!(self.mode, Hold::GameStateThenEnter(_)) {
            recipient.released.get_or_insert("enter");
        }
    }
    /// Routes a message of a deferred object type: `Some` to send it now
    /// (the client entered and nothing is waiting before it), `None` when it
    /// waits for EnterGame.
    pub fn defer(&mut self, reservation_id: &str, message: (T, usize)) -> Option<T> {
        let recipient = self.recipients.entry(reservation_id.into()).or_default();
        let main_clear =
            self.mode == Hold::Off || (recipient.released.is_some() && recipient.queue.is_empty());
        let delay_passed = self.deferred_delay.is_zero() || recipient.deferred_open;
        if recipient.entered && recipient.deferred.is_empty() && main_clear && delay_passed {
            return Some(message.0);
        }
        recipient.deferred.push_back(message);
        None
    }
    /// Routes one message: `Some` to send it now, `None` when it was held.
    /// `preview` is its GameState-only form, when it carries GameState #0.
    pub fn offer(
        &mut self,
        reservation_id: &str,
        message: (T, usize),
        gameplay: bool,
        preview: Option<(T, usize)>,
        now: Duration,
    ) -> Option<T> {
        if self.mode == Hold::Off || !gameplay {
            return Some(message.0);
        }
        let recipient = self.recipients.entry(reservation_id.into()).or_default();
        if recipient.released.is_some() && recipient.queue.is_empty() {
            return Some(message.0);
        }
        recipient.first_held.get_or_insert(now);
        // The latest GameState form wins until it is sent.
        if !recipient.preview_sent && preview.is_some() {
            recipient.preview = preview;
        }
        recipient.queue.push_back(message);
        if recipient.queue.len() > MAX_HELD {
            recipient.released.get_or_insert("queue_full");
        }
        None
    }
    /// Advances due stages and drains released queues within the reply
    /// bounds left (`messages`, `bytes`). Returns the messages to send, in
    /// order, and the stages reached.
    pub fn drain(
        &mut self,
        now: Duration,
        mut messages: usize,
        mut bytes: usize,
    ) -> (Vec<T>, Vec<Stage>) {
        let mut out = Vec::new();
        let mut stages = Vec::new();
        let delay = self.mode.delay();
        for (reservation_id, recipient) in &mut self.recipients {
            let due = matches!(
                (delay, recipient.first_held),
                (Some(delay), Some(first)) if now.saturating_sub(first) >= delay
            );
            if due && recipient.released.is_none() {
                match self.mode {
                    Hold::DelayAll(_) => recipient.released = Some("delay"),
                    Hold::GameStateThenEnter(_)
                        if !recipient.preview_sent
                            && messages > 0
                            && recipient
                                .preview
                                .as_ref()
                                .is_some_and(|(_, size)| *size <= bytes) =>
                    {
                        let (preview, size) = recipient.preview.take().expect("preview fits");
                        messages -= 1;
                        bytes -= size;
                        out.push(preview);
                        recipient.preview_sent = true;
                        stages.push(Stage {
                            reservation_id: reservation_id.clone(),
                            stage: "gamestate_sent",
                            trigger: "delay",
                            queued: recipient.queue.len(),
                        });
                    }
                    _ => {}
                }
            }
            let Some(trigger) = recipient.released else {
                continue;
            };
            if !recipient.released_noted {
                recipient.released_noted = true;
                stages.push(Stage {
                    reservation_id: reservation_id.clone(),
                    stage: "released",
                    trigger,
                    queued: recipient.queue.len(),
                });
            }
            while let Some((_, size)) = recipient.queue.front() {
                if messages == 0 || *size > bytes {
                    break;
                }
                let (message, size) = recipient.queue.pop_front().expect("front");
                messages -= 1;
                bytes -= size;
                out.push(message);
            }
        }
        // Deferred types follow once the client entered and the main queue
        // has drained.
        for (reservation_id, recipient) in &mut self.recipients {
            let main_clear = self.mode == Hold::Off
                || (recipient.released.is_some() && recipient.queue.is_empty());
            if recipient.entered {
                recipient.entered_at.get_or_insert(now);
            }
            let delay_passed = recipient
                .entered_at
                .is_some_and(|at| now.saturating_sub(at) >= self.deferred_delay);
            if !recipient.entered || !main_clear || !delay_passed {
                continue;
            }
            if recipient.deferred.is_empty() {
                recipient.deferred_open = true;
                continue;
            }
            if !recipient.deferred_noted {
                recipient.deferred_noted = true;
                stages.push(Stage {
                    reservation_id: reservation_id.clone(),
                    stage: "deferred_released",
                    trigger: "enter",
                    queued: recipient.deferred.len(),
                });
            }
            while let Some((_, size)) = recipient.deferred.front() {
                if messages == 0 || *size > bytes {
                    break;
                }
                let (message, size) = recipient.deferred.pop_front().expect("front");
                messages -= 1;
                bytes -= size;
                out.push(message);
            }
            if recipient.deferred.is_empty() {
                recipient.deferred_open = true;
            }
        }
        (out, stages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn modes_parse() {
        assert_eq!(
            Hold::parse(None, None),
            Ok(Hold::GameStateThenEnter(DEFAULT_DELAY))
        );
        assert_eq!(
            Hold::parse(Some("delay-all"), Some("3000")),
            Ok(Hold::DelayAll(ms(3000)))
        );
        assert_eq!(Hold::parse(Some("off"), None), Ok(Hold::Off));
        assert_eq!(
            Hold::parse(Some("gamestate-then-enter"), Some("0")),
            Ok(Hold::GameStateThenEnter(ms(0)))
        );
        assert_eq!(
            Hold::GameStateThenEnter(ms(1500)).describe(),
            "gamestate-then-enter:1500ms"
        );
        assert_eq!(
            Hold::parse(Some("enter"), None),
            Err("invalid_v212_snapshot_hold")
        );
        for bad in ["x", "999999", "-1"] {
            assert_eq!(
                Hold::parse(None, Some(bad)),
                Err("invalid_v212_snapshot_delay")
            );
        }
    }

    #[test]
    fn a_new_match_keeps_only_the_named_reservations() {
        let mode = Hold::GameStateThenEnter(ms(1_500));
        let mut old = Holds::new(mode);
        for id in ["results", "waiting", "gone"] {
            old.offer(id, (1, 1), true, None, ms(0));
        }
        old.entered("results");
        old.entered("gone");
        let mut holds = Holds::new(mode).with_kept(old, |id| id != "gone");
        assert_eq!(holds.reservations(), ["results", "waiting"]);
        // What waited goes out first, then new messages at once.
        assert_eq!(holds.drain(ms(50), 10, 100).0, [1]);
        assert_eq!(holds.offer("results", (2, 1), true, None, ms(60)), Some(2));
        // The others wait for their own EnterGame.
        assert_eq!(holds.offer("waiting", (3, 1), true, None, ms(60)), None);
        assert_eq!(holds.offer("gone", (4, 1), true, None, ms(60)), None);
    }

    #[test]
    fn dme_level_messages_pass() {
        for wire in [[0x00, 0x0c], [0x02, 0x0c], [0x00, 0x05], [0x00, 0x11]] {
            assert!(passes(&wire));
        }
        for wire in [[0x00, 0x08], [0x02, 0x15], [0x00, 0x09], [0x03, 0xea]] {
            assert!(!passes(&wire));
        }
    }

    #[test]
    fn gamestate_first_then_everything_on_enter_in_order() {
        let mut holds = Holds::new(Hold::GameStateThenEnter(ms(1500)));
        assert_eq!(
            holds.offer("r", (0, 10), true, Some((100, 5)), ms(1000)),
            None
        );
        for n in 1..4 {
            assert_eq!(
                holds.offer("r", (n, 10), true, Some((200, 5)), ms(1000)),
                None
            );
        }
        assert_eq!(holds.offer("r", (99, 10), false, None, ms(1000)), Some(99));
        // Before the delay nothing goes; at it, only the first GameState form.
        assert_eq!(holds.drain(ms(2499), 100, 1000).0, Vec::<i32>::new());
        let (out, stages) = holds.drain(ms(2500), 100, 1000);
        assert_eq!(out, [200]);
        assert_eq!(stages[0].stage, "gamestate_sent");
        assert_eq!(stages[0].queued, 4);
        assert!(holds.drain(ms(9000), 100, 1000).0.is_empty());
        holds.entered("r");
        assert_eq!(holds.offer("r", (4, 10), true, None, ms(9001)), None);
        let (out, stages) = holds.drain(ms(9002), 3, 1000);
        assert_eq!(out, [0, 1, 2]);
        assert_eq!(
            stages,
            [Stage {
                reservation_id: "r".into(),
                stage: "released",
                trigger: "enter",
                queued: 5
            }]
        );
        assert_eq!(holds.drain(ms(9003), 100, 15).0, [3]);
        assert_eq!(holds.drain(ms(9004), 100, 1000).0, [4]);
        assert_eq!(holds.offer("r", (5, 10), true, None, ms(9005)), Some(5));
        holds.forget("r");
        assert_eq!(holds.offer("r", (6, 10), true, None, ms(9006)), None);
    }

    #[test]
    fn exhausted_reply_budgets_retain_the_preview_for_retry() {
        // Neither zero message slots nor insufficient payload bytes may consume it.
        for (slots, bytes) in [(0, 100), (1, 19)] {
            let mut holds = Holds::new(Hold::GameStateThenEnter(ms(0)));
            assert_eq!(holds.offer("r", (1, 100), true, Some((9, 20)), ms(0)), None);
            let (out, stages) = holds.drain(ms(0), slots, bytes);
            assert!(out.is_empty());
            assert!(stages.is_empty());
            let (retry, stages) = holds.drain(ms(1), 1, 20);
            assert_eq!(retry, [9], "a later reply must send the retained preview");
            assert_eq!(stages.len(), 1);
            assert_eq!(stages[0].stage, "gamestate_sent");
            assert!(
                holds.drain(ms(2), 1, 20).0.is_empty(),
                "preview sends only once"
            );
            holds.entered("r");
            assert_eq!(
                holds.drain(ms(3), 1, 100).0,
                [1],
                "full snapshot remains queued until entry"
            );
        }
    }

    #[test]
    fn deferred_types_wait_for_enter_and_the_main_queue() {
        let mut holds = Holds::new(Hold::DelayAll(ms(3000)));
        assert_eq!(holds.offer("r", (1, 10), true, None, ms(0)), None);
        assert_eq!(holds.defer("r", (50, 10)), None);
        // The delay releases the main queue, not the deferred one.
        let (out, _) = holds.drain(ms(3000), 10, 1000);
        assert_eq!(out, [1]);
        assert!(holds.drain(ms(4000), 10, 1000).0.is_empty());
        holds.entered("r");
        assert_eq!(holds.defer("r", (51, 10)), None);
        let (out, stages) = holds.drain(ms(4001), 10, 1000);
        assert_eq!(out, [50, 51]);
        assert_eq!(stages[0].stage, "deferred_released");
        assert_eq!(stages[0].queued, 2);
        // After that, deferred types go straight out.
        assert_eq!(holds.defer("r", (52, 10)), Some(52));
        // With the hold off, they still wait for EnterGame.
        let mut off = Holds::new(Hold::Off);
        assert_eq!(off.defer("r", (1, 10)), None);
        off.entered("r");
        assert_eq!(off.drain(ms(0), 10, 100).0, [1]);
    }

    #[test]
    fn deferred_types_can_wait_a_delay_after_enter() {
        let mut holds = Holds::new(Hold::Off).with_deferred_delay(ms(5000));
        assert_eq!(holds.defer("r", (1, 10)), None);
        holds.entered("r");
        // First seen entered at 1000: nothing before 6000.
        assert!(holds.drain(ms(1000), 10, 100).0.is_empty());
        assert_eq!(holds.defer("r", (2, 10)), None, "still waiting");
        assert!(holds.drain(ms(5999), 10, 100).0.is_empty());
        let (out, stages) = holds.drain(ms(6000), 10, 100);
        assert_eq!(out, [1, 2]);
        assert_eq!(stages[0].stage, "deferred_released");
        // Then straight out.
        assert_eq!(holds.defer("r", (3, 10)), Some(3));
        // A recipient that never had deferred messages opens after the delay too.
        let mut quiet = Holds::<u8>::new(Hold::Off).with_deferred_delay(ms(5000));
        quiet.entered("q");
        quiet.drain(ms(0), 10, 100);
        assert_eq!(quiet.defer("q", (7, 10)), None);
        quiet.drain(ms(5000), 10, 100);
        assert_eq!(quiet.defer("q", (8, 10)), Some(8));
    }

    #[test]
    fn delay_all_releases_without_enter_and_off_never_holds() {
        let mut holds = Holds::new(Hold::DelayAll(ms(3000)));
        assert_eq!(holds.offer("r", (1, 10), true, Some((9, 5)), ms(100)), None);
        holds.entered("r");
        assert!(holds.drain(ms(3099), 10, 100).0.is_empty());
        let (out, stages) = holds.drain(ms(3100), 10, 100);
        assert_eq!(out, [1]);
        assert_eq!((stages[0].stage, stages[0].trigger), ("released", "delay"));
        let mut off = Holds::new(Hold::Off);
        assert_eq!(off.offer("r", (1, 10), true, None, ms(0)), Some(1));
    }
}
