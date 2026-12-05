//! UNO: the authoritative card-game rules.
//!
//! Like the quiz [`crate::Session`], this module is pure: it owns no clock, no
//! sockets and no storage, so every rule — the deck, the deal, legality,
//! direction, penalties and the UNO call — is unit-testable in microseconds.
//! The server keeps one [`UnoState`] per room and never trusts a client with a
//! hand: [`UnoState::to_value`] redacts every hand but the viewer's.
//!
//! # Rules implemented
//!
//! * 108-card deck: per colour 0 once, 1–9 twice, Skip/Reverse/DrawTwo twice,
//!   plus four Wild and four Wild Draw Four.
//! * Seven cards dealt to every seat; the first non-wild card is turned up.
//! * A card is legal when it matches the current colour, matches the top card's
//!   kind, or is wild.
//! * Skip, Reverse, Draw Two and Wild Draw Four act on the next seat.
//! * Drawing gives one card; if it is playable the seat may play it or pass.
//! * A seat left with one card must declare UNO or it can be caught (and is
//!   caught automatically when its next turn begins).
//!
//! Penalty stacking is deliberately not implemented: it is an optional house
//! rule, and [`UnoRules::stacking`] stays `false` until a mode asks for it.

use forgebrain_json::{obj, Value};

/// Fewest seats a match can start with.
pub const MIN_PLAYERS: usize = 2;
/// Most seats a match can hold.
pub const MAX_PLAYERS: usize = 10;
/// Cards dealt to every seat.
pub const HAND_SIZE: usize = 7;
/// Cards in a complete deck.
pub const DECK_SIZE: usize = 108;

/// The four UNO colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Color {
    /// Red.
    Red,
    /// Yellow.
    Yellow,
    /// Green.
    Green,
    /// Blue.
    Blue,
}

impl Color {
    /// All four, in deck order.
    pub const ALL: [Color; 4] = [Color::Red, Color::Yellow, Color::Green, Color::Blue];

    /// Wire id.
    pub const fn as_str(self) -> &'static str {
        match self {
            Color::Red => "red",
            Color::Yellow => "yellow",
            Color::Green => "green",
            Color::Blue => "blue",
        }
    }

    /// Parse a wire id.
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|color| color.as_str() == raw)
    }

    /// Russian label for the table.
    pub const fn label(self) -> &'static str {
        match self {
            Color::Red => "Красный",
            Color::Yellow => "Жёлтый",
            Color::Green => "Зелёный",
            Color::Blue => "Синий",
        }
    }
}

/// What a card does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    /// A number card, 0–9.
    Number(u8),
    /// Next seat loses its turn.
    Skip,
    /// Direction of play flips.
    Reverse,
    /// Next seat draws two and loses its turn.
    DrawTwo,
    /// Colour is chosen by the player.
    Wild,
    /// Colour is chosen and the next seat draws four.
    WildDrawFour,
}

impl CardKind {
    /// Wire id.
    pub const fn as_str(self) -> &'static str {
        match self {
            CardKind::Number(_) => "number",
            CardKind::Skip => "skip",
            CardKind::Reverse => "reverse",
            CardKind::DrawTwo => "draw_two",
            CardKind::Wild => "wild",
            CardKind::WildDrawFour => "wild_draw_four",
        }
    }

    /// Short label used on the card face.
    pub const fn symbol(self) -> &'static str {
        match self {
            CardKind::Number(_) => "",
            CardKind::Skip => "⊘",
            CardKind::Reverse => "⇄",
            CardKind::DrawTwo => "+2",
            CardKind::Wild => "★",
            CardKind::WildDrawFour => "+4",
        }
    }
}

/// One card. `color` is `None` exactly for the two wild kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Card {
    /// The printed colour, or `None` for a wild.
    pub color: Option<Color>,
    /// What the card does.
    pub kind: CardKind,
}

impl Card {
    /// A number card.
    pub const fn number(color: Color, value: u8) -> Self {
        Self {
            color: Some(color),
            kind: CardKind::Number(value),
        }
    }

    /// A coloured action card.
    pub const fn action(color: Color, kind: CardKind) -> Self {
        Self {
            color: Some(color),
            kind,
        }
    }

    /// A wild card.
    pub const fn wild(kind: CardKind) -> Self {
        Self { color: None, kind }
    }

    /// True for Wild and Wild Draw Four.
    pub const fn is_wild(self) -> bool {
        matches!(self.kind, CardKind::Wild | CardKind::WildDrawFour)
    }

    /// The printed colour, if any.
    pub const fn color(self) -> Option<Color> {
        self.color
    }

    /// A stable wire/state key, e.g. `red:7` or `wild:+4`.
    pub fn key(self) -> String {
        let color = self.color.map(Color::as_str).unwrap_or("wild");
        match self.kind {
            CardKind::Number(value) => format!("{color}:{value}"),
            other => format!("{color}:{}", other.as_str()),
        }
    }

    /// Wire shape. Wild cards carry `"color": null`.
    pub fn to_value(self) -> Value {
        obj! {
            "color" => self.color.map(|color| Value::from(color.as_str())).unwrap_or(Value::Null),
            "kind" => self.kind.as_str(),
            "value" => match self.kind {
                CardKind::Number(value) => Value::from(value),
                _ => Value::Null,
            },
            "symbol" => self.kind.symbol(),
            "key" => self.key(),
        }
    }

    /// True when this card may be played on `top` while `current` is the active
    /// colour. Wild Draw Four legality (no matching colour in hand) is checked
    /// by [`UnoState::play`], because it needs the whole hand.
    pub fn matches(self, top: Card, current: Color) -> bool {
        if self.is_wild() {
            return true;
        }
        self.color == Some(current) || self.kind == top.kind
    }

    /// Points this card is worth when scoring a finished hand.
    pub const fn points(self) -> u32 {
        match self.kind {
            CardKind::Number(value) => value as u32,
            CardKind::Skip | CardKind::Reverse | CardKind::DrawTwo => 20,
            CardKind::Wild | CardKind::WildDrawFour => 50,
        }
    }
}

/// Parse the stable key written by [`Card::key`].
fn card_from_key(key: &str) -> Option<Card> {
    let (color, kind) = key.split_once(':')?;
    let color = if color == "wild" {
        None
    } else {
        Some(Color::parse(color)?)
    };
    let kind = match kind {
        "0" => CardKind::Number(0),
        "1" => CardKind::Number(1),
        "2" => CardKind::Number(2),
        "3" => CardKind::Number(3),
        "4" => CardKind::Number(4),
        "5" => CardKind::Number(5),
        "6" => CardKind::Number(6),
        "7" => CardKind::Number(7),
        "8" => CardKind::Number(8),
        "9" => CardKind::Number(9),
        "skip" => CardKind::Skip,
        "reverse" => CardKind::Reverse,
        "draw_two" => CardKind::DrawTwo,
        "wild" => CardKind::Wild,
        "wild_draw_four" => CardKind::WildDrawFour,
        _ => return None,
    };
    if color.is_none() != matches!(kind, CardKind::Wild | CardKind::WildDrawFour) {
        return None;
    }
    Some(Card { color, kind })
}

/// A complete, unshuffled deck.
pub fn full_deck() -> Vec<Card> {
    let mut deck = Vec::with_capacity(DECK_SIZE);
    for color in Color::ALL {
        deck.push(Card::number(color, 0));
        for value in 1..=9 {
            deck.push(Card::number(color, value));
            deck.push(Card::number(color, value));
        }
        for kind in [CardKind::Skip, CardKind::Reverse, CardKind::DrawTwo] {
            deck.push(Card::action(color, kind));
            deck.push(Card::action(color, kind));
        }
    }
    for _ in 0..4 {
        deck.push(Card::wild(CardKind::Wild));
        deck.push(Card::wild(CardKind::WildDrawFour));
    }
    deck
}

/// A tiny deterministic generator, so a replay with the same seed deals the
/// same hands. It is not cryptographic and is never used for secrets.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            0
        } else {
            (self.next() % bound as u64) as usize
        }
    }
}

/// Deterministic Fisher–Yates.
fn shuffle(cards: &mut [Card], seed: u64) {
    let mut rng = Rng::new(seed);
    for index in (1..cards.len()).rev() {
        let swap = rng.below(index + 1);
        cards.swap(index, swap);
    }
}

/// Match lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnoPhase {
    /// Players are gathering; no hands dealt.
    Lobby,
    /// Cards are live.
    Playing,
    /// Somebody emptied their hand.
    Finished,
}

impl UnoPhase {
    /// Wire id.
    pub const fn as_str(self) -> &'static str {
        match self {
            UnoPhase::Lobby => "lobby",
            UnoPhase::Playing => "playing",
            UnoPhase::Finished => "finished",
        }
    }
}

/// Tunable rules. The defaults are classic UNO; a future mode can change them
/// without touching the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnoRules {
    /// Cards dealt at the start.
    pub hand_size: usize,
    /// Minimum seats to start.
    pub min_players: usize,
    /// Maximum seats.
    pub max_players: usize,
    /// Allow +2/+4 to be stacked (off by default).
    pub stacking: bool,
    /// Require that a Wild Draw Four is only legal when the hand has no card of
    /// the current colour.
    pub wild_four_requires_no_color: bool,
    /// Cards drawn when a missing UNO call is caught.
    pub uno_penalty: usize,
    /// Catch a missed UNO automatically when the exposed seat's turn begins.
    pub auto_penalty: bool,
}

impl Default for UnoRules {
    fn default() -> Self {
        Self {
            hand_size: HAND_SIZE,
            min_players: MIN_PLAYERS,
            max_players: MAX_PLAYERS,
            stacking: false,
            wild_four_requires_no_color: true,
            uno_penalty: 2,
            auto_penalty: true,
        }
    }
}

impl UnoRules {
    /// Wire shape for the client.
    pub fn to_value(self) -> Value {
        obj! {
            "hand_size" => self.hand_size,
            "min_players" => self.min_players,
            "max_players" => self.max_players,
            "stacking" => self.stacking,
            "wild_four_requires_no_color" => self.wild_four_requires_no_color,
            "uno_penalty" => self.uno_penalty,
        }
    }
}

/// One seat.
#[derive(Debug, Clone, PartialEq)]
pub struct UnoPlayer {
    /// Account id.
    pub user_id: i64,
    /// Display name captured at join time.
    pub name: String,
    /// Private hand.
    pub hand: Vec<Card>,
    /// True while the socket (or the account's poll) is live.
    pub connected: bool,
    /// The seat called UNO after dropping to one card.
    pub called_uno: bool,
    /// Points banked from finished matches in this room.
    pub score: u32,
}

impl UnoPlayer {
    /// Public row: never contains the hand.
    pub fn to_value(&self) -> Value {
        obj! {
            "id" => self.user_id,
            "name" => self.name.as_str(),
            "cards" => self.hand.len(),
            "connected" => self.connected,
            "called_uno" => self.called_uno,
            "score" => self.score,
        }
    }
}

/// A player action, already parsed from the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnoAction {
    /// Play a hand index, optionally choosing a colour for a wild, optionally
    /// declaring UNO in the same breath.
    Play {
        /// Index into the player's own hand.
        index: usize,
        /// Chosen colour for a wild card.
        color: Option<Color>,
        /// Declare UNO when this play leaves one card.
        declare_uno: bool,
    },
    /// Draw one card.
    Draw,
    /// End the turn after drawing a playable card.
    Pass,
    /// Declare UNO while exposed.
    DeclareUno,
    /// Catch another seat that did not declare UNO.
    Catch {
        /// The exposed seat.
        target: i64,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnoError {
    /// Not enough seats.
    NotEnoughPlayers,
    /// Too many seats.
    TooManyPlayers,
    /// The account is already seated.
    AlreadyJoined,
    /// The account is not in this room.
    NotSeated,
    /// The match already started.
    AlreadyStarted,
    /// The match has not started.
    NotStarted,
    /// The match is over.
    Finished,
    /// The action belongs to another seat.
    NotYourTurn,
    /// The hand index does not exist.
    InvalidCard,
    /// The card cannot be played now.
    IllegalMove,
    /// A wild card needs a chosen colour.
    ColorRequired,
    /// Wild Draw Four is not legal while the hand holds the current colour.
    WildFourNotAllowed,
    /// There is nothing to pass.
    NothingToPass,
    /// The seat is not exposed to a UNO catch.
    NotExposed,
    /// A catch was attempted by the exposed seat itself.
    SelfCatch,
}

impl UnoError {
    /// Stable machine code.
    pub const fn code(self) -> &'static str {
        match self {
            UnoError::NotEnoughPlayers => "not_enough_players",
            UnoError::TooManyPlayers => "too_many_players",
            UnoError::AlreadyJoined => "already_joined",
            UnoError::NotSeated => "not_seated",
            UnoError::AlreadyStarted => "already_started",
            UnoError::NotStarted => "not_started",
            UnoError::Finished => "finished",
            UnoError::NotYourTurn => "not_your_turn",
            UnoError::InvalidCard => "invalid_card",
            UnoError::IllegalMove => "illegal_move",
            UnoError::ColorRequired => "color_required",
            UnoError::WildFourNotAllowed => "wild_four_not_allowed",
            UnoError::NothingToPass => "nothing_to_pass",
            UnoError::NotExposed => "not_exposed",
            UnoError::SelfCatch => "self_catch",
        }
    }

    /// Human message for the table.
    pub const fn message(self) -> &'static str {
        match self {
            UnoError::NotEnoughPlayers => "нужно минимум два игрока",
            UnoError::TooManyPlayers => "слишком много игроков",
            UnoError::AlreadyJoined => "вы уже за столом",
            UnoError::NotSeated => "вы не за этим столом",
            UnoError::AlreadyStarted => "матч уже начался",
            UnoError::NotStarted => "матч ещё не начался",
            UnoError::Finished => "матч завершён",
            UnoError::NotYourTurn => "сейчас не ваш ход",
            UnoError::InvalidCard => "такой карты нет в руке",
            UnoError::IllegalMove => "эту карту нельзя сыграть",
            UnoError::ColorRequired => "выберите цвет",
            UnoError::WildFourNotAllowed => "на руке есть карта текущего цвета",
            UnoError::NothingToPass => "сначала возьмите карту",
            UnoError::NotExposed => "некому объявлять UNO",
            UnoError::SelfCatch => "нельзя поймать себя",
        }
    }
}

/// Authoritative state of one UNO match.
#[derive(Debug, Clone, PartialEq)]
pub struct UnoState {
    /// Lifecycle phase.
    pub phase: UnoPhase,
    /// Rules in force.
    pub rules: UnoRules,
    /// Seats in join order.
    pub players: Vec<UnoPlayer>,
    /// Face-down pile.
    pub draw_pile: Vec<Card>,
    /// Face-up pile, last element on top.
    pub discard: Vec<Card>,
    /// Active colour after the last wild.
    pub current_color: Option<Color>,
    /// `1` clockwise, `-1` counter-clockwise.
    pub direction: i8,
    /// Index of the seat to act.
    pub current: usize,
    /// Winner's account id.
    pub winner: Option<i64>,
    /// Seats that must declare UNO (or be caught).
    pub exposed: Vec<i64>,
    /// After a draw, the only hand index that may be played this turn.
    pub must_play: Option<usize>,
    /// Deal/reshuffle seed.
    pub seed: u64,
    /// Reshuffle counter, so each shuffle differs but replays still match.
    pub shuffle_round: u64,
    /// Turns taken, for diagnostics.
    pub turn: u64,
    /// Recent human-readable events.
    pub log: Vec<String>,
}

impl UnoState {
    /// A fresh lobby.
    pub fn new(rules: UnoRules, seed: u64) -> Self {
        Self {
            phase: UnoPhase::Lobby,
            rules,
            players: Vec::new(),
            draw_pile: Vec::new(),
            discard: Vec::new(),
            current_color: None,
            direction: 1,
            current: 0,
            winner: None,
            exposed: Vec::new(),
            must_play: None,
            seed,
            shuffle_round: 0,
            turn: 0,
            log: Vec::new(),
        }
    }

    /// Seat an account. Rejoining after a disconnect is allowed while the match
    /// is still in the lobby; during play the same account takes its seat back.
    pub fn join(&mut self, user_id: i64, name: impl Into<String>) -> Result<(), UnoError> {
        if let Some(player) = self.players.iter_mut().find(|p| p.user_id == user_id) {
            player.connected = true;
            return Ok(());
        }
        if self.phase != UnoPhase::Lobby {
            return Err(UnoError::AlreadyStarted);
        }
        if self.players.len() >= self.rules.max_players {
            return Err(UnoError::TooManyPlayers);
        }
        self.players.push(UnoPlayer {
            user_id,
            name: name.into(),
            hand: Vec::new(),
            connected: true,
            called_uno: false,
            score: 0,
        });
        Ok(())
    }

    /// Remove a seat. A seat that leaves mid-match returns its hand to the
    /// draw pile and the turn advances.
    pub fn leave(&mut self, user_id: i64) -> bool {
        let Some(index) = self.index_of(user_id) else {
            return false;
        };
        let mut player = self.players.remove(index);
        if self.phase == UnoPhase::Playing {
            self.draw_pile.append(&mut player.hand);
            shuffle(&mut self.draw_pile, self.seed ^ self.shuffle_round);
            self.exposed.retain(|exposed| *exposed != user_id);
            if self.players.len() < self.rules.min_players {
                self.phase = UnoPhase::Finished;
                self.winner = None;
                return true;
            }
            if index < self.current {
                self.current -= 1;
            } else if self.current >= self.players.len() {
                self.current = 0;
            }
            self.must_play = None;
        }
        true
    }

    /// Mark a seat connected or disconnected without removing it.
    pub fn set_connected(&mut self, user_id: i64, connected: bool) -> bool {
        match self.players.iter_mut().find(|p| p.user_id == user_id) {
            Some(player) => {
                player.connected = connected;
                true
            }
            None => false,
        }
    }

    /// The seat index for an account.
    pub fn index_of(&self, user_id: i64) -> Option<usize> {
        self.players.iter().position(|p| p.user_id == user_id)
    }

    /// The seat that must act.
    pub fn current_user(&self) -> Option<i64> {
        self.players.get(self.current).map(|p| p.user_id)
    }

    /// Top face-up card.
    pub fn top(&self) -> Option<Card> {
        self.discard.last().copied()
    }

    /// The active colour (falls back to the top card's colour).
    pub fn active_color(&self) -> Option<Color> {
        self.current_color
            .or_else(|| self.top().and_then(Card::color))
    }

    /// True when `card` could be played right now, including the Wild Draw
    /// Four hand restriction for `user_id`.
    pub fn is_playable_for(&self, user_id: i64, card: Card) -> bool {
        if !self.is_playable(card) {
            return false;
        }
        if card.kind == CardKind::WildDrawFour && self.rules.wild_four_requires_no_color {
            if let (Some(color), Some(seat)) = (self.active_color(), self.index_of(user_id)) {
                if self.players[seat]
                    .hand
                    .iter()
                    .any(|held| held.color == Some(color))
                {
                    return false;
                }
            }
        }
        true
    }

    /// True when `card` could be played right now (ignoring the wild-four hand
    /// restriction, which [`Self::play`] enforces).
    pub fn is_playable(&self, card: Card) -> bool {
        let Some(top) = self.top() else {
            return true;
        };
        let Some(color) = self.active_color() else {
            return true;
        };
        card.matches(top, color)
    }

    /// Deal and flip the starting card.
    pub fn start(&mut self) -> Result<(), UnoError> {
        if self.phase != UnoPhase::Lobby {
            return Err(UnoError::AlreadyStarted);
        }
        if self.players.len() < self.rules.min_players {
            return Err(UnoError::NotEnoughPlayers);
        }
        if self.players.len() > self.rules.max_players {
            return Err(UnoError::TooManyPlayers);
        }
        self.draw_pile = full_deck();
        shuffle(&mut self.draw_pile, self.seed);
        self.discard.clear();
        self.winner = None;
        self.exposed.clear();
        self.must_play = None;
        self.direction = 1;
        self.current = 0;
        self.turn = 1;
        for player in &mut self.players {
            player.hand.clear();
            player.called_uno = false;
            for _ in 0..self.rules.hand_size {
                if let Some(card) = self.draw_pile.pop() {
                    player.hand.push(card);
                }
            }
        }
        // Turn up the first non-wild card; wilds go back under the pile.
        let mut attempts = 0;
        while attempts < DECK_SIZE {
            attempts += 1;
            let Some(card) = self.draw_pile.pop() else {
                break;
            };
            if card.is_wild() {
                self.draw_pile.insert(0, card);
            } else {
                self.discard.push(card);
                break;
            }
        }
        self.current_color = self.top().and_then(Card::color);
        self.phase = UnoPhase::Playing;
        self.log.push("Матч начался".into());
        // A starting action card takes effect on the first seat.
        match self.top().map(|card| card.kind) {
            Some(CardKind::Skip) => self.advance(1),
            Some(CardKind::Reverse) => {
                self.direction = -1;
                self.advance(1);
            }
            Some(CardKind::DrawTwo) => {
                self.give(self.current, 2);
                self.advance(1);
            }
            _ => {}
        }
        Ok(())
    }

    /// Reset a finished match to the lobby, keeping seats and banked scores.
    pub fn reset_for_rematch(&mut self) {
        if self.phase != UnoPhase::Finished {
            return;
        }
        self.phase = UnoPhase::Lobby;
        self.draw_pile.clear();
        self.discard.clear();
        self.current_color = None;
        self.direction = 1;
        self.current = 0;
        self.winner = None;
        self.exposed.clear();
        self.must_play = None;
        self.turn = 0;
        self.log.clear();
        for player in &mut self.players {
            player.hand.clear();
            player.called_uno = false;
        }
    }

    /// Play a card.
    pub fn play(
        &mut self,
        user_id: i64,
        index: usize,
        chosen: Option<Color>,
        declare_uno: bool,
    ) -> Result<(), UnoError> {
        self.require_turn(user_id)?;
        let seat = self.index_of(user_id).ok_or(UnoError::NotSeated)?;
        let Some(card) = self.players[seat].hand.get(index).copied() else {
            return Err(UnoError::InvalidCard);
        };
        if let Some(required) = self.must_play {
            if index != required {
                return Err(UnoError::IllegalMove);
            }
        }
        if !self.is_playable(card) {
            return Err(UnoError::IllegalMove);
        }
        if card.kind == CardKind::WildDrawFour && self.rules.wild_four_requires_no_color {
            if let Some(color) = self.active_color() {
                let holds_colour = self.players[seat]
                    .hand
                    .iter()
                    .enumerate()
                    .any(|(other, held)| other != index && held.color == Some(color));
                if holds_colour {
                    return Err(UnoError::WildFourNotAllowed);
                }
            }
        }
        let color = if card.is_wild() {
            let color = chosen.ok_or(UnoError::ColorRequired)?;
            Some(color)
        } else {
            card.color
        };
        self.players[seat].hand.remove(index);
        self.discard.push(card);
        self.current_color = color;
        self.must_play = None;
        self.log
            .push(format!("{} сыграл {}", self.players[seat].name, card.key()));
        if self.players[seat].hand.is_empty() {
            self.finish(user_id);
            return Ok(());
        }
        if self.players[seat].hand.len() == 1 {
            if declare_uno {
                self.players[seat].called_uno = true;
                self.exposed.retain(|exposed| *exposed != user_id);
                self.log.push("UNO!".into());
            } else {
                self.players[seat].called_uno = false;
                if !self.exposed.contains(&user_id) {
                    self.exposed.push(user_id);
                }
            }
        } else {
            self.players[seat].called_uno = false;
            self.exposed.retain(|exposed| *exposed != user_id);
        }
        match card.kind {
            CardKind::Skip => {
                self.log.push("Ход пропущен".into());
                self.advance(2);
            }
            CardKind::Reverse => {
                self.direction = -self.direction;
                self.log.push("Направление изменено".into());
                if self.players.len() == 2 {
                    self.advance(2);
                } else {
                    self.advance(1);
                }
            }
            CardKind::DrawTwo => {
                self.give(self.next_seat(), 2);
                self.log.push("Следующий берёт две карты".into());
                self.advance(2);
            }
            CardKind::WildDrawFour => {
                self.give(self.next_seat(), 4);
                self.log.push("Следующий берёт четыре карты".into());
                self.advance(2);
            }
            _ => self.advance(1),
        }
        Ok(())
    }

    /// Draw one card. A playable draw keeps the turn; anything else passes it.
    pub fn draw(&mut self, user_id: i64) -> Result<(), UnoError> {
        self.require_turn(user_id)?;
        if self.must_play.is_some() {
            return Err(UnoError::IllegalMove);
        }
        let seat = self.index_of(user_id).ok_or(UnoError::NotSeated)?;
        let Some(card) = self.draw_one() else {
            self.advance(1);
            return Ok(());
        };
        self.players[seat].hand.push(card);
        self.log
            .push(format!("{} взял карту", self.players[seat].name));
        if self.is_playable(card) {
            self.must_play = Some(self.players[seat].hand.len() - 1);
        } else {
            self.advance(1);
        }
        Ok(())
    }

    /// Pass after a playable draw.
    pub fn pass(&mut self, user_id: i64) -> Result<(), UnoError> {
        self.require_turn(user_id)?;
        if self.must_play.is_none() {
            return Err(UnoError::NothingToPass);
        }
        self.must_play = None;
        self.advance(1);
        Ok(())
    }

    /// Declare UNO while exposed.
    pub fn declare_uno(&mut self, user_id: i64) -> Result<(), UnoError> {
        let seat = self.index_of(user_id).ok_or(UnoError::NotSeated)?;
        if !self.exposed.contains(&user_id) || self.players[seat].hand.len() != 1 {
            return Err(UnoError::NotExposed);
        }
        self.players[seat].called_uno = true;
        self.exposed.retain(|exposed| *exposed != user_id);
        self.log.push("UNO!".into());
        Ok(())
    }

    /// Catch a seat that failed to declare UNO.
    pub fn catch_uno(&mut self, caller: i64, target: i64) -> Result<(), UnoError> {
        if caller == target {
            return Err(UnoError::SelfCatch);
        }
        let seat = self.index_of(target).ok_or(UnoError::NotSeated)?;
        if !self.exposed.contains(&target)
            || self.players[seat].hand.len() != 1
            || self.players[seat].called_uno
        {
            return Err(UnoError::NotExposed);
        }
        self.give(seat, self.rules.uno_penalty);
        self.players[seat].called_uno = true;
        self.exposed.retain(|exposed| *exposed != target);
        self.log.push(format!(
            "{} поймал {} без UNO",
            self.display_name(caller),
            self.players[seat].name
        ));
        Ok(())
    }

    fn display_name(&self, user_id: i64) -> String {
        self.index_of(user_id)
            .and_then(|index| self.players.get(index))
            .map(|player| player.name.clone())
            .unwrap_or_else(|| "Игрок".to_string())
    }

    fn require_turn(&self, user_id: i64) -> Result<(), UnoError> {
        if self.phase == UnoPhase::Finished {
            return Err(UnoError::Finished);
        }
        if self.phase != UnoPhase::Playing {
            return Err(UnoError::NotStarted);
        }
        if self.current_user() != Some(user_id) {
            return Err(UnoError::NotYourTurn);
        }
        Ok(())
    }

    fn next_seat(&self) -> usize {
        if self.players.is_empty() {
            0
        } else {
            let len = self.players.len() as isize;
            (self.current as isize + self.direction as isize).rem_euclid(len) as usize
        }
    }

    fn advance(&mut self, steps: usize) {
        if self.players.is_empty() {
            return;
        }
        let len = self.players.len() as isize;
        let mut index = self.current as isize;
        for _ in 0..steps {
            index = (index + self.direction as isize).rem_euclid(len);
        }
        self.current = index as usize;
        self.must_play = None;
        self.turn += 1;
        self.settle_exposed();
    }

    /// A seat that never called UNO pays when its turn comes around again.
    fn settle_exposed(&mut self) {
        if !self.rules.auto_penalty {
            return;
        }
        let current_user = self.current_user();
        let Some(target) = current_user.filter(|user| self.exposed.contains(user)) else {
            return;
        };
        let Some(seat) = self.index_of(target) else {
            self.exposed.retain(|exposed| *exposed != target);
            return;
        };
        if !self.players[seat].called_uno {
            self.give(seat, self.rules.uno_penalty);
            self.players[seat].called_uno = true;
            self.exposed.retain(|exposed| *exposed != target);
            self.log.push(format!(
                "{} забыл UNO и берёт карты",
                self.players[seat].name
            ));
        }
    }

    fn give(&mut self, seat: usize, count: usize) {
        for _ in 0..count {
            let Some(card) = self.draw_one() else {
                break;
            };
            if let Some(player) = self.players.get_mut(seat) {
                player.hand.push(card);
            }
        }
    }

    fn draw_one(&mut self) -> Option<Card> {
        if self.draw_pile.is_empty() {
            self.reshuffle();
        }
        self.draw_pile.pop()
    }

    /// Recycle the discard pile (keeping its top card) when the draw pile runs
    /// dry. The discard can legitimately be empty, in which case nothing can be
    /// drawn and the turn simply passes.
    fn reshuffle(&mut self) {
        if self.discard.len() <= 1 {
            return;
        }
        let top = self.discard.pop();
        let mut recycled = std::mem::take(&mut self.discard);
        self.shuffle_round = self.shuffle_round.wrapping_add(1);
        shuffle(&mut recycled, self.seed ^ self.shuffle_round);
        self.draw_pile = recycled;
        if let Some(top) = top {
            self.discard.push(top);
        }
    }

    fn finish(&mut self, winner: i64) {
        self.phase = UnoPhase::Finished;
        self.winner = Some(winner);
        self.exposed.clear();
        self.must_play = None;
        let points: u32 = self
            .players
            .iter()
            .filter(|player| player.user_id != winner)
            .flat_map(|player| player.hand.iter())
            .map(|card| card.points())
            .sum();
        if let Some(player) = self.players.iter_mut().find(|p| p.user_id == winner) {
            player.score = player.score.saturating_add(points);
            self.log
                .push(format!("{} победил (+{points})", player.name));
        }
    }

    /// Public state for one viewer. Every other hand is reduced to a count.
    pub fn to_value(&self, viewer: i64) -> Value {
        let viewer_seat = self.index_of(viewer);
        let hand = viewer_seat
            .and_then(|index| self.players.get(index))
            .map(|player| {
                Value::Array(
                    player
                        .hand
                        .iter()
                        .enumerate()
                        .map(|(index, card)| {
                            let mut value = card.to_value();
                            value.set("index", Value::from(index));
                            value.set("playable", Value::Bool(self.is_playable_for(viewer, *card)));
                            value
                        })
                        .collect(),
                )
            })
            .unwrap_or(Value::Null);
        obj! {
            "phase" => self.phase.as_str(),
            "current_color" => self.active_color().map(|color| Value::from(color.as_str())).unwrap_or(Value::Null),
            "direction" => self.direction,
            "current" => self.current_user().map(Value::from).unwrap_or(Value::Null),
            "winner" => self.winner.map(Value::from).unwrap_or(Value::Null),
            "top" => self.top().map(Card::to_value).unwrap_or(Value::Null),
            "draw_count" => self.draw_pile.len(),
            "discard_count" => self.discard.len(),
            "turn" => self.turn,
            "exposed" => Value::Array(self.exposed.iter().map(|id| Value::from(*id)).collect()),
            // The forced-draw index belongs to the current seat's private hand.
            "must_play" => if viewer_seat == Some(self.current) {
                self.must_play.map(Value::from).unwrap_or(Value::Null)
            } else {
                Value::Null
            },
            "you" => viewer,
            "hand" => hand,
            "players" => Value::Array(self.players.iter().enumerate().map(|(index, player)| {
                let mut value = player.to_value();
                value.set("current", Value::Bool(index == self.current));
                value
            }).collect()),
            "rules" => self.rules.to_value(),
            "log" => Value::Array(self.log.iter().rev().take(8).rev().cloned().map(Value::from).collect()),
        }
    }

    /// Lobby-list shape: seats and counts, no hands.
    pub fn to_public_value(&self) -> Value {
        obj! {
            "phase" => self.phase.as_str(),
            "players" => Value::Array(self.players.iter().map(UnoPlayer::to_value).collect()),
            "started" => self.phase != UnoPhase::Lobby,
            "winner" => self.winner.map(Value::from).unwrap_or(Value::Null),
            "current_color" => self.active_color().map(|color| Value::from(color.as_str())).unwrap_or(Value::Null),
            "top" => self.top().map(Card::to_value).unwrap_or(Value::Null),
            "turn" => self.turn,
        }
    }

    /// Full state for the JSON store. Unlike [`Self::to_value`] this keeps
    /// every hand, because the server needs to resume the match after a
    /// restart; it must never be sent to a client.
    pub fn to_storage(&self) -> Value {
        obj! {
            "phase" => self.phase.as_str(),
            "rules" => obj! {
                "hand_size" => self.rules.hand_size,
                "min_players" => self.rules.min_players,
                "max_players" => self.rules.max_players,
                "stacking" => self.rules.stacking,
                "wild_four_requires_no_color" => self.rules.wild_four_requires_no_color,
                "uno_penalty" => self.rules.uno_penalty,
                "auto_penalty" => self.rules.auto_penalty,
            },
            "players" => Value::Array(self.players.iter().map(|player| obj! {
                "id" => player.user_id,
                "name" => player.name.clone(),
                "hand" => Value::Array(player.hand.iter().map(|card| Value::from(card.key())).collect()),
                "connected" => player.connected,
                "called_uno" => player.called_uno,
                "score" => player.score,
            }).collect()),
            "draw_pile" => Value::Array(self.draw_pile.iter().map(|card| Value::from(card.key())).collect()),
            "discard" => Value::Array(self.discard.iter().map(|card| Value::from(card.key())).collect()),
            "current_color" => self.current_color.map(|color| Value::from(color.as_str())).unwrap_or(Value::Null),
            "direction" => self.direction,
            "current" => self.current,
            "winner" => self.winner.map(Value::from).unwrap_or(Value::Null),
            "exposed" => Value::Array(self.exposed.iter().map(|id| Value::from(*id)).collect()),
            "must_play" => self.must_play.map(Value::from).unwrap_or(Value::Null),
            "seed" => self.seed,
            "shuffle_round" => self.shuffle_round,
            "turn" => self.turn,
            "log" => Value::Array(self.log.iter().cloned().map(Value::from).collect()),
        }
    }

    /// Rebuild a persisted match. Returns `None` for a document that cannot be
    /// trusted, so one damaged room never prevents the server from booting.
    pub fn from_storage(value: &Value) -> Option<Self> {
        let rules_value = value.get("rules");
        let rules = UnoRules {
            hand_size: rules_value
                .get("hand_size")
                .as_u64()
                .unwrap_or(HAND_SIZE as u64) as usize,
            min_players: rules_value
                .get("min_players")
                .as_u64()
                .unwrap_or(MIN_PLAYERS as u64) as usize,
            max_players: rules_value
                .get("max_players")
                .as_u64()
                .unwrap_or(MAX_PLAYERS as u64) as usize,
            stacking: rules_value.get("stacking").as_bool().unwrap_or(false),
            wild_four_requires_no_color: rules_value
                .get("wild_four_requires_no_color")
                .as_bool()
                .unwrap_or(true),
            uno_penalty: rules_value.get("uno_penalty").as_u64().unwrap_or(2) as usize,
            auto_penalty: rules_value.get("auto_penalty").as_bool().unwrap_or(true),
        };
        if rules.hand_size == 0
            || rules.min_players < MIN_PLAYERS
            || rules.max_players < rules.min_players
        {
            return None;
        }
        let mut state = UnoState::new(rules, value.get("seed").as_u64().unwrap_or(0));
        state.phase = match value.get("phase").as_str()? {
            "lobby" => UnoPhase::Lobby,
            "playing" => UnoPhase::Playing,
            "finished" => UnoPhase::Finished,
            _ => return None,
        };
        for row in value.get("players").as_array()? {
            let mut hand = Vec::new();
            for key in row.get("hand").as_array()? {
                hand.push(card_from_key(key.as_str()?)?);
            }
            state.players.push(UnoPlayer {
                user_id: row.get("id").as_i64()?,
                name: row.get("name").as_str().unwrap_or_default().to_string(),
                hand,
                connected: false,
                called_uno: row.get("called_uno").as_bool().unwrap_or(false),
                score: row.get("score").as_u64().unwrap_or(0) as u32,
            });
        }
        for key in value.get("draw_pile").as_array()? {
            state.draw_pile.push(card_from_key(key.as_str()?)?);
        }
        for key in value.get("discard").as_array()? {
            state.discard.push(card_from_key(key.as_str()?)?);
        }
        state.current_color = value.get("current_color").as_str().and_then(Color::parse);
        state.direction = if value.get("direction").as_i64().unwrap_or(1) < 0 {
            -1
        } else {
            1
        };
        state.current = value.get("current").as_u64().unwrap_or(0) as usize;
        state.winner = value.get("winner").as_i64();
        state.exposed = value
            .get("exposed")
            .as_array()
            .map(|rows| rows.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        state.must_play = value.get("must_play").as_u64().map(|index| index as usize);
        state.shuffle_round = value.get("shuffle_round").as_u64().unwrap_or(0);
        state.turn = value.get("turn").as_u64().unwrap_or(0);
        state.log = value
            .get("log")
            .as_array()
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if state.players.is_empty() {
            return None;
        }
        if state.current >= state.players.len() {
            state.current = 0;
        }
        if state.phase != UnoPhase::Lobby && state.discard.is_empty() {
            return None;
        }
        Some(state)
    }

    /// Parse an action from its wire object.
    pub fn parse_action(value: &Value) -> Option<UnoAction> {
        match value.get("type").as_str()? {
            "play" => Some(UnoAction::Play {
                index: value.get("index").as_u64()? as usize,
                color: value.get("color").as_str().and_then(Color::parse),
                declare_uno: value.get("declare_uno").as_bool().unwrap_or(false),
            }),
            "draw" => Some(UnoAction::Draw),
            "pass" => Some(UnoAction::Pass),
            "declare_uno" => Some(UnoAction::DeclareUno),
            "catch" => Some(UnoAction::Catch {
                target: value.get("target").as_i64()?,
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lobby(seats: usize) -> UnoState {
        let mut state = UnoState::new(UnoRules::default(), 7);
        for seat in 0..seats {
            assert_eq!(state.join(100 + seat as i64, format!("p{seat}")), Ok(()));
        }
        state
    }

    fn started(seats: usize) -> UnoState {
        let mut state = lobby(seats);
        assert_eq!(state.start(), Ok(()));
        state
    }

    /// Put a known hand and top card on the table, so a test exercises exactly
    /// one rule instead of hunting for a legal move in a random deal.
    fn rig(state: &mut UnoState, seat: usize, hand: Vec<Card>, top: Card) {
        state.phase = UnoPhase::Playing;
        state.players[seat].hand = hand;
        state.discard = vec![top];
        state.current_color = top.color;
        state.current = seat;
        state.must_play = None;
        state.exposed.clear();
        state.winner = None;
        state.direction = 1;
        state.turn = 1;
    }

    #[test]
    fn a_match_survives_a_storage_round_trip() {
        let mut state = started(3);
        let _ = state.play(100, 0, None, false);
        for player in &mut state.players {
            player.connected = false;
        }
        let encoded = state.to_storage();
        let restored = UnoState::from_storage(&encoded).expect("restores");
        assert_eq!(restored.to_storage().to_string(), encoded.to_string());
        assert_eq!(restored.players.len(), 3);
        assert_eq!(restored.phase, state.phase);
        assert_eq!(restored.current, state.current);
    }

    #[test]
    fn a_storage_document_with_an_unknown_card_is_rejected() {
        let mut encoded = started(2).to_storage();
        let mut players = encoded
            .get("players")
            .as_array()
            .cloned()
            .unwrap_or_default();
        players[0].set("hand", Value::Array(vec![Value::from("red:99")]));
        encoded.set("players", Value::Array(players));
        assert!(UnoState::from_storage(&encoded).is_none());
    }

    #[test]
    fn a_deck_has_108_cards_with_the_right_multiplicities() {
        let deck = full_deck();
        assert_eq!(deck.len(), DECK_SIZE);
        for color in Color::ALL {
            let of = |kind: CardKind| {
                deck.iter()
                    .filter(|card| card.color == Some(color) && card.kind == kind)
                    .count()
            };
            assert_eq!(of(CardKind::Number(0)), 1);
            for value in 1..=9 {
                assert_eq!(of(CardKind::Number(value)), 2);
            }
            assert_eq!(of(CardKind::Skip), 2);
            assert_eq!(of(CardKind::Reverse), 2);
            assert_eq!(of(CardKind::DrawTwo), 2);
        }
        assert_eq!(
            deck.iter()
                .filter(|card| card.kind == CardKind::Wild)
                .count(),
            4
        );
        assert_eq!(
            deck.iter()
                .filter(|card| card.kind == CardKind::WildDrawFour)
                .count(),
            4
        );
    }

    #[test]
    fn the_same_seed_deals_the_same_hands() {
        let a = started(4);
        let b = started(4);
        assert_eq!(a.players, b.players);
        assert_eq!(a.discard, b.discard);
    }

    #[test]
    fn dealing_takes_seven_cards_and_turns_up_a_coloured_card() {
        let state = started(3);
        for player in &state.players {
            assert_eq!(player.hand.len(), HAND_SIZE);
        }
        let top = state.top().expect("top card");
        assert!(!top.is_wild());
        assert_eq!(state.current_color, top.color);
        assert_eq!(state.phase, UnoPhase::Playing);
    }

    #[test]
    fn seats_are_capped_and_duplicates_are_idempotent() {
        let mut state = lobby(MAX_PLAYERS);
        assert_eq!(state.join(999, "late"), Err(UnoError::TooManyPlayers));
        assert_eq!(state.join(100, "again"), Ok(()));
        assert_eq!(state.players.len(), MAX_PLAYERS);
    }

    #[test]
    fn a_match_needs_two_seats() {
        let mut state = lobby(1);
        assert_eq!(state.start(), Err(UnoError::NotEnoughPlayers));
    }

    #[test]
    fn only_the_current_seat_may_act() {
        let mut state = started(2);
        let other = state.players[1].user_id;
        assert_eq!(state.draw(other), Err(UnoError::NotYourTurn));
    }

    #[test]
    fn colour_match_and_kind_match_are_legal_and_a_mismatch_is_not() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![
                Card::number(Color::Red, 5),
                Card::number(Color::Blue, 9),
                Card::number(Color::Red, 9),
            ],
            Card::number(Color::Red, 3),
        );
        assert!(state.is_playable(Card::number(Color::Red, 5)));
        assert!(state.is_playable(Card::number(Color::Blue, 3)));
        assert!(!state.is_playable(Card::number(Color::Blue, 9)));
        assert_eq!(state.play(100, 1, None, false), Err(UnoError::IllegalMove));
        assert_eq!(state.play(100, 0, None, false), Ok(()));
    }

    #[test]
    fn a_number_card_cannot_be_played_on_a_different_number_of_another_colour() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Green, 4)],
            Card::number(Color::Red, 7),
        );
        assert!(!state.is_playable(Card::number(Color::Green, 4)));
    }

    #[test]
    fn skip_advances_two_seats() {
        let mut state = started(3);
        rig(
            &mut state,
            0,
            vec![
                Card::action(Color::Red, CardKind::Skip),
                Card::number(Color::Blue, 1),
            ],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.current_user(), Some(102));
    }

    #[test]
    fn reverse_flips_direction_and_two_players_skip() {
        let mut state = started(3);
        rig(
            &mut state,
            0,
            vec![
                Card::action(Color::Red, CardKind::Reverse),
                Card::number(Color::Blue, 1),
            ],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.direction, -1);
        assert_eq!(state.current_user(), Some(102));

        let mut duel = started(2);
        rig(
            &mut duel,
            0,
            vec![
                Card::action(Color::Red, CardKind::Reverse),
                Card::number(Color::Blue, 1),
            ],
            Card::number(Color::Red, 3),
        );
        assert_eq!(duel.play(100, 0, None, false), Ok(()));
        // With two seats a reverse acts as a skip: same seat again.
        assert_eq!(duel.current_user(), Some(100));
    }

    #[test]
    fn draw_two_makes_the_next_seat_draw_and_lose_the_turn() {
        let mut state = started(3);
        rig(
            &mut state,
            0,
            vec![
                Card::action(Color::Red, CardKind::DrawTwo),
                Card::number(Color::Blue, 1),
            ],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.players[1].hand.len(), HAND_SIZE + 2);
        assert_eq!(state.current_user(), Some(102));
    }

    #[test]
    fn wild_needs_a_colour_and_sets_it() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::wild(CardKind::Wild), Card::number(Color::Blue, 1)],
            Card::number(Color::Red, 3),
        );
        assert_eq!(
            state.play(100, 0, None, false),
            Err(UnoError::ColorRequired)
        );
        assert_eq!(state.play(100, 0, Some(Color::Green), false), Ok(()));
        assert_eq!(state.active_color(), Some(Color::Green));
        assert_eq!(state.current_user(), Some(101));
    }

    #[test]
    fn wild_four_is_refused_while_the_hand_holds_the_current_colour() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![
                Card::wild(CardKind::WildDrawFour),
                Card::number(Color::Red, 1),
            ],
            Card::number(Color::Red, 3),
        );
        assert_eq!(
            state.play(100, 0, Some(Color::Blue), false),
            Err(UnoError::WildFourNotAllowed)
        );

        let mut clean = started(2);
        rig(
            &mut clean,
            0,
            vec![
                Card::wild(CardKind::WildDrawFour),
                Card::number(Color::Blue, 1),
            ],
            Card::number(Color::Red, 3),
        );
        assert_eq!(clean.play(100, 0, Some(Color::Blue), false), Ok(()));
        assert_eq!(clean.players[1].hand.len(), HAND_SIZE + 4);
        assert_eq!(clean.current_user(), Some(100));
    }

    #[test]
    fn drawing_an_unplayable_card_passes_the_turn() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Blue, 9)],
            Card::number(Color::Red, 3),
        );
        state.draw_pile = vec![Card::number(Color::Green, 8)];
        assert_eq!(state.draw(100), Ok(()));
        assert_eq!(state.players[0].hand.len(), 2);
        assert_eq!(state.current_user(), Some(101));
    }

    #[test]
    fn drawing_a_playable_card_keeps_the_turn_and_only_that_card_may_be_played() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Blue, 9)],
            Card::number(Color::Red, 3),
        );
        state.draw_pile = vec![Card::number(Color::Red, 8)];
        assert_eq!(state.draw(100), Ok(()));
        assert_eq!(state.current_user(), Some(100));
        assert_eq!(state.must_play, Some(1));
        assert_eq!(
            state.to_value(100).get("must_play").as_u64(),
            Some(1),
            "the current seat must see its forced index"
        );
        assert!(
            state.to_value(101).get("must_play").is_null(),
            "other seats must not learn the forced hand index"
        );
        assert_eq!(state.play(100, 0, None, false), Err(UnoError::IllegalMove));
        assert_eq!(state.play(100, 1, None, false), Ok(()));
        assert_eq!(state.current_user(), Some(101));
    }

    #[test]
    fn passing_is_only_possible_after_a_draw() {
        let mut state = started(2);
        assert_eq!(state.pass(100), Err(UnoError::NothingToPass));
        state.draw_pile = vec![Card::number(Color::Red, 8)];
        assert_eq!(state.draw(100), Ok(()));
        assert_eq!(state.pass(100), Ok(()));
        assert_eq!(state.current_user(), Some(101));
    }

    #[test]
    fn the_draw_pile_recycles_the_discard_when_it_runs_dry() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Blue, 9)],
            Card::number(Color::Red, 3),
        );
        state.discard = vec![
            Card::number(Color::Red, 3),
            Card::number(Color::Green, 4),
            Card::number(Color::Blue, 4),
        ];
        state.draw_pile.clear();
        assert_eq!(state.draw(100), Ok(()));
        // One card is still on the discard, two went back into the pile and one
        // was drawn.
        assert_eq!(state.discard.len(), 1);
        assert_eq!(state.draw_pile.len(), 1);
        assert_eq!(state.shuffle_round, 1);
    }

    #[test]
    fn emptying_the_hand_finishes_the_match_and_scores_the_rest() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Red, 5)],
            Card::number(Color::Red, 3),
        );
        state.players[1].hand = vec![Card::number(Color::Blue, 9), Card::wild(CardKind::Wild)];
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.phase, UnoPhase::Finished);
        assert_eq!(state.winner, Some(100));
        assert_eq!(state.players[0].score, 9 + 50);
    }

    #[test]
    fn a_seat_left_with_one_card_is_exposed_until_it_calls_uno() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Red, 5), Card::number(Color::Red, 6)],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.exposed, vec![100]);
        assert_eq!(state.declare_uno(100), Ok(()));
        assert!(state.exposed.is_empty());
        assert!(state.players[0].called_uno);
    }

    #[test]
    fn declaring_in_the_play_call_avoids_exposure() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Red, 5), Card::number(Color::Red, 6)],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, true), Ok(()));
        assert!(state.exposed.is_empty());
        assert!(state.players[0].called_uno);
    }

    #[test]
    fn an_opponent_can_catch_a_missing_uno_and_the_penalty_is_two() {
        let mut state = started(3);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Red, 5), Card::number(Color::Red, 6)],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.catch_uno(101, 100), Ok(()));
        assert_eq!(state.players[0].hand.len(), 1 + 2);
        assert!(state.exposed.is_empty());
        assert_eq!(state.catch_uno(100, 100), Err(UnoError::SelfCatch));
    }

    #[test]
    fn a_missed_uno_is_also_penalised_when_the_turn_returns() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Red, 5), Card::number(Color::Red, 6)],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.exposed, vec![100]);
        // Seat 1 plays a matching card, bringing the turn back to seat 0.
        state.players[1].hand = vec![
            Card::number(Color::Red, 7),
            Card::number(Color::Blue, 7),
            Card::number(Color::Green, 7),
        ];
        assert_eq!(state.play(101, 0, None, false), Ok(()));
        // Seat 0 forgot to call and drew the penalty; seat 1 is untouched.
        assert_eq!(state.players[0].hand.len(), 1 + 2);
        assert!(state.exposed.is_empty());
    }

    #[test]
    fn leaving_mid_match_returns_the_hand_and_finishes_below_the_minimum() {
        let mut state = started(2);
        let before = state.draw_pile.len();
        let hand = state.players[0].hand.len();
        assert!(state.leave(100));
        assert_eq!(state.phase, UnoPhase::Finished);
        assert_eq!(state.winner, None);
        assert!(state.draw_pile.len() >= before + hand - 1);
    }

    #[test]
    fn leaving_three_player_match_keeps_the_game_going() {
        let mut state = started(3);
        assert!(state.leave(101));
        assert_eq!(state.phase, UnoPhase::Playing);
        assert_eq!(state.players.len(), 2);
        assert!(state.current < state.players.len());
    }

    #[test]
    fn the_viewer_sees_only_their_own_hand() {
        let state = started(3);
        let value = state.to_value(100);
        let hand = value.get("hand").as_array().expect("hand");
        assert_eq!(hand.len(), HAND_SIZE);
        // Player rows carry counts, never cards.
        let rows = value.get("players").as_array().expect("players");
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.get("cards").as_u64() == Some(7)));
        assert!(rows.iter().all(|row| row.get("hand").is_null()));
    }

    #[test]
    fn actions_round_trip_through_the_wire_parser() {
        let play = obj! { "type" => "play", "index" => 2, "color" => "red", "declare_uno" => true };
        assert_eq!(
            UnoState::parse_action(&play),
            Some(UnoAction::Play {
                index: 2,
                color: Some(Color::Red),
                declare_uno: true,
            })
        );
        assert_eq!(
            UnoState::parse_action(&obj! { "type" => "draw" }),
            Some(UnoAction::Draw)
        );
        assert_eq!(
            UnoState::parse_action(&obj! { "type" => "catch", "target" => 42 }),
            Some(UnoAction::Catch { target: 42 })
        );
        assert_eq!(UnoState::parse_action(&obj! { "type" => "bogus" }), None);
    }

    #[test]
    fn a_finished_match_refuses_further_actions() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Red, 5)],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        assert_eq!(state.draw(101), Err(UnoError::Finished));
    }

    #[test]
    fn a_full_match_can_be_played_to_a_winner() {
        // A long deterministic playout: every seat plays its first legal card,
        // otherwise draws. It must terminate with a winner and never panic.
        let mut state = started(4);
        let mut guard = 0;
        while state.phase == UnoPhase::Playing && guard < 5_000 {
            guard += 1;
            let seat = state.current;
            let user = state.players[seat].user_id;
            let forced = state.must_play;
            let playable = forced.or_else(|| {
                state.players[seat]
                    .hand
                    .iter()
                    .position(|card| state.is_playable_for(user, *card))
            });
            match playable {
                Some(index) => {
                    let card = state.players[seat].hand[index];
                    let color = card.is_wild().then_some(Color::Red);
                    if state.play(user, index, color, true).is_err() {
                        break;
                    }
                }
                None => {
                    if state.draw(user).is_err() {
                        break;
                    }
                }
            }
        }
        assert_eq!(state.phase, UnoPhase::Finished);
        assert!(state.winner.is_some());
    }

    #[test]
    fn a_finished_match_can_be_reset_for_a_rematch() {
        let mut state = started(2);
        rig(
            &mut state,
            0,
            vec![Card::number(Color::Red, 5)],
            Card::number(Color::Red, 3),
        );
        assert_eq!(state.play(100, 0, None, false), Ok(()));
        let scores: Vec<u32> = state.players.iter().map(|p| p.score).collect();
        state.reset_for_rematch();
        assert_eq!(state.phase, UnoPhase::Lobby);
        assert!(state.winner.is_none());
        assert!(state.players.iter().all(|p| p.hand.is_empty()));
        assert_eq!(
            state.players.iter().map(|p| p.score).collect::<Vec<_>>(),
            scores
        );
        assert_eq!(state.start(), Ok(()));
        assert_eq!(state.phase, UnoPhase::Playing);
    }
}
