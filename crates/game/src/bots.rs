//! Bots: synthetic players that fill a room so nobody has to play alone.
//!
//! A bot is a real [`crate::PlayerState`] in every way that matters to the
//! game — it takes a seat, scores, appears in the standings, can be hit by
//! powers and can be reshuffled like anyone else. What it does not have is a
//! socket. The room clock asks [`Session::bots_ready_to_answer`] once a second
//! and, when the answer is yes, calls the same [`Session::answer`] a human
//! would.
//!
//! # Honesty
//!
//! The decision never reads `Question::correct_index`. [`Bot::decide`] sees
//! only [`BotView`] — the question text, the options *in this bot's own board
//! order*, the live options and its own profile. It forms a belief by matching
//! the option texts against a knowledge table the bot "knows", which is a
//! separate world from the answer key. A bot that happens to be right is right
//! because its knowledge matched, not because it peeked. That keeps the
//! guarantee enforceable: there is no code path from the answer key into the
//! decision.
//!
//! Everything is seeded from the session seed plus the bot's own id, so a replay
//! of the same room produces the same answers. Nothing here reads a clock or a
//! random device.
//!
//! Two people can send a bot into a room:
//!
//! * the host, to fill out their own lobby (`Session::add_lobby_bots`), and
//! * Owner or Cheater, into any room at all (`Session::send_bot`).

use crate::PlayerState;

/// Smallest accuracy a bot may be given, as a percentage.
pub const MIN_SKILL: u8 = 10;
/// Largest accuracy a bot may be given. Never 100: a bot that cannot miss makes
/// the game pointless.
pub const MAX_SKILL: u8 = 95;
/// Hard cap on bots in one room, whatever anyone asks for.
pub const MAX_BOTS_PER_ROOM: usize = 20;

/// Difficulty of a bot. The band decides how good the bot is at the knowledge
/// check, how much time it takes and how steady it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difficulty {
    /// Slow, uncertain, often wrong.
    Easy,
    /// The middle of the road.
    Medium,
    /// Quick and usually right.
    Hard,
    /// Very good, still beatable.
    Expert,
}

impl Difficulty {
    /// Every level, weakest first.
    pub const ALL: [Difficulty; 4] = [
        Difficulty::Easy,
        Difficulty::Medium,
        Difficulty::Hard,
        Difficulty::Expert,
    ];

    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Difficulty::Easy => "easy",
            Difficulty::Medium => "medium",
            Difficulty::Hard => "hard",
            Difficulty::Expert => "expert",
        }
    }

    /// Human title for the panel.
    pub const fn title(self) -> &'static str {
        match self {
            Difficulty::Easy => "Лёгкий",
            Difficulty::Medium => "Средний",
            Difficulty::Hard => "Сложный",
            Difficulty::Expert => "Эксперт",
        }
    }

    /// Parse a wire name; unknown input is rejected rather than defaulted to a
    /// strong bot.
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_lowercase().as_str() {
            "easy" | "лёгкий" | "легкий" => Difficulty::Easy,
            "medium" | "средний" => Difficulty::Medium,
            "hard" | "сложный" => Difficulty::Hard,
            "expert" | "эксперт" => Difficulty::Expert,
            _ => return None,
        })
    }

    /// Base share of questions this difficulty gets right, in percent.
    ///
    /// These are the *centre* of the band; [`Temper::skill_band`] widens it and
    /// the per-question certainty decides where inside it a given question
    /// lands.
    pub const fn base_accuracy(self) -> u8 {
        match self {
            Difficulty::Easy => 40,
            Difficulty::Medium => 62,
            Difficulty::Hard => 80,
            Difficulty::Expert => 92,
        }
    }

    /// How much of the timer elapses before the bot answers, in percent.
    pub const fn base_hesitation(self) -> u8 {
        match self {
            Difficulty::Easy => 68,
            Difficulty::Medium => 50,
            Difficulty::Hard => 33,
            Difficulty::Expert => 24,
        }
    }
}

/// A bot's playing character. The temper changes *how* the same difficulty
/// plays: how variable the accuracy is, how much it risks a low-confidence
/// guess, and how it spreads its answer timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Temper {
    /// Unhurried, steady, rarely takes a chance.
    Calm,
    /// Quick to press, sometimes punished by speed.
    Fast,
    /// Spends the extra second, steadier on hard questions.
    Analyst,
    /// Guesses more, swings between brilliant and careless.
    Risky,
    /// No single habit; mixes the others.
    Versatile,
}

impl Temper {
    /// Every temper, in panel order.
    pub const ALL: [Temper; 5] = [
        Temper::Calm,
        Temper::Fast,
        Temper::Analyst,
        Temper::Risky,
        Temper::Versatile,
    ];

    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Temper::Calm => "calm",
            Temper::Fast => "fast",
            Temper::Analyst => "analyst",
            Temper::Risky => "risky",
            Temper::Versatile => "versatile",
        }
    }

    /// Human title for the panel.
    pub const fn title(self) -> &'static str {
        match self {
            Temper::Calm => "Спокойный",
            Temper::Fast => "Быстрый",
            Temper::Analyst => "Аналитик",
            Temper::Risky => "Рискованный",
            Temper::Versatile => "Универсальный",
        }
    }

    /// Parse a wire name.
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_lowercase().as_str() {
            "calm" | "спокойный" => Temper::Calm,
            "fast" | "быстрый" => Temper::Fast,
            "analyst" | "аналитик" => Temper::Analyst,
            "risky" | "рискованный" => Temper::Risky,
            "versatile" | "универсальный" => Temper::Versatile,
            _ => return None,
        })
    }

    /// Multiplier on the difficulty's base accuracy, in percent (100 = as is).
    const fn accuracy_scale(self) -> i32 {
        match self {
            Temper::Calm => 104,
            Temper::Fast => 92,
            Temper::Analyst => 106,
            Temper::Risky => 88,
            Temper::Versatile => 100,
        }
    }

    /// How far the per-question accuracy may wander around the centre, in
    /// percentage points.
    const fn spread(self) -> i32 {
        match self {
            Temper::Calm => 6,
            Temper::Fast => 16,
            Temper::Analyst => 5,
            Temper::Risky => 26,
            Temper::Versatile => 14,
        }
    }

    /// Share of the timer, in percent, added or removed around the difficulty's
    /// base hesitation.
    const fn haste(self) -> i32 {
        match self {
            Temper::Calm => 18,
            Temper::Fast => -26,
            Temper::Analyst => 12,
            Temper::Risky => -8,
            Temper::Versatile => 0,
        }
    }

    /// How much a bot of this temper believes a weak guess. Risky bots guess
    /// far more often; analysts only when they actually know something.
    const fn guess_threshold(self) -> u32 {
        match self {
            Temper::Calm => 28,
            Temper::Fast => 45,
            Temper::Analyst => 18,
            Temper::Risky => 70,
            Temper::Versatile => 40,
        }
    }
}

/// Canned avatars a bot may wear.
///
/// These are short letter tokens rather than emoji on purpose: a token renders
/// in every font and on every platform, while a colour emoji silently turns
/// into a blank box where the system font lacks it — and a bot's avatar is the
/// thing a player glances at. The list is closed: nothing a client sends becomes
/// an avatar unless it is one of these.
pub const AVATARS: [&str; 12] = ["A", "B", "C", "D", "E", "F", "G", "H", "K", "L", "M", "N"];

/// Everything that makes one bot behave the way it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bot {
    /// Stable per-room identity; also the seat id (`bot:<n>`).
    pub id: u32,
    /// Display name, shown to everyone as a normal player.
    pub name: String,
    /// Avatar token, from [`AVATARS`].
    pub avatar: String,
    /// How good the bot is.
    pub difficulty: Difficulty,
    /// How the bot plays.
    pub temper: Temper,
    /// Chance of answering correctly, in percent. Derived from difficulty and
    /// temper at creation and kept so the panel can show it.
    pub skill: u8,
    /// How late in the round the bot answers, as a fraction of the timer in
    /// percent: 0 answers immediately, 100 answers at the buzzer.
    pub hesitation: u8,
    /// Correct answers across the bot's lifetime.
    pub wins: u32,
    /// Games finished behind first place.
    pub losses: u32,
    /// Matches played (finished or still running).
    pub matches: u32,
    /// Correct answers this session, and answers given, for the live accuracy.
    pub correct_total: u32,
    /// Answers given this session.
    pub answers_total: u32,
    /// Sum of the seconds this bot waited before answering, for the mean.
    pub wait_total_secs: u64,
}

impl Bot {
    /// A bot with `id`, named `name`, at `difficulty` with `temper`, clamped
    /// into the supported ranges.
    pub fn new(id: u32, name: impl Into<String>, difficulty: Difficulty, temper: Temper) -> Self {
        let name = name.into();
        let mut bot = Self {
            id,
            avatar: AVATARS[(id as usize) % AVATARS.len()].to_string(),
            name,
            difficulty,
            temper,
            skill: 0,
            hesitation: 0,
            wins: 0,
            losses: 0,
            matches: 0,
            correct_total: 0,
            answers_total: 0,
            wait_total_secs: 0,
        };
        bot.skill = band_skill(difficulty, temper, 0, 0);
        bot.hesitation = band_hesitation(difficulty, temper, 0, 0);
        bot
    }

    /// A bot built from a seed, so a room's default lobby is reproducible.
    pub fn seeded(
        id: u32,
        name: impl Into<String>,
        seed: u64,
        difficulty: Difficulty,
        temper: Temper,
    ) -> Self {
        let mut bot = Self::new(id, name, difficulty, temper);
        bot.avatar = AVATARS
            [(mix(seed, u64::from(id), 0x4156_4154) % AVATARS.len() as u64) as usize]
            .to_string();
        bot
    }

    /// The seat id this bot occupies.
    pub fn sid(&self) -> String {
        format!("bot:{}", self.id)
    }

    /// Mean accuracy across the bot's answers, in percent.
    pub fn mean_accuracy(&self) -> u8 {
        if self.answers_total == 0 {
            return 0;
        }
        ((self.correct_total as u64 * 100) / self.answers_total as u64) as u8
    }

    /// Mean seconds waited before answering.
    pub fn mean_wait_secs(&self) -> u32 {
        if self.answers_total == 0 {
            return 0;
        }
        (self.wait_total_secs / self.answers_total as u64) as u32
    }

    /// Record one answer: whether it was right, and how long the bot waited.
    pub fn record_answer(&mut self, correct: bool, waited_secs: u64) {
        self.answers_total += 1;
        self.wait_total_secs += waited_secs;
        if correct {
            self.correct_total += 1;
        }
    }

    /// Record a finished match for the bot. `place` is its 1-based standing.
    pub fn record_match(&mut self, place: usize) {
        self.matches += 1;
        if place == 1 {
            self.wins += 1;
        } else {
            self.losses += 1;
        }
    }

    /// How much this bot trusts its own knowledge for `question`, 0..=100.
    ///
    /// This is the per-question certainty that keeps accuracy from looking like
    /// a fixed dice roll: the same bot is more sure on questions it "knows"
    /// and visibly unsure on ones it does not.
    pub fn certainty(&self, seed: u64, question: usize) -> u8 {
        let centre = band_skill(self.difficulty, self.temper, seed, 0) as i32;
        let spread = self.temper.spread();
        let roll =
            (mix(seed ^ 0x4345_5254, u64::from(self.id), question as u64) % 201) as i32 - 100;
        (centre + roll * spread / 100).clamp(MIN_SKILL as i32, MAX_SKILL as i32) as u8
    }

    /// The second of the round, out of `timer`, at which this bot answers.
    ///
    /// Always at least 1, so a bot never answers before the question is visible,
    /// and strictly below the timer, so it never answers after the buzzer.
    pub fn answer_at(&self, seed: u64, question: usize, timer: u64) -> u64 {
        let span = timer.max(2) - 1;
        let base = band_hesitation(self.difficulty, self.temper, seed, u64::from(self.id));
        let base = u64::from(base).min(100);
        let base = span * base / 100;
        // Per-round jitter so several bots do not move in lockstep, and so a
        // single bot is not metronomic.
        let spread = 1 + self.temper.spread() as u64 / 6;
        let jitter = mix(seed ^ 0x9e37_79b9, u64::from(self.id), question as u64) % (spread + 1);
        (base + jitter).clamp(1, timer.saturating_sub(1).max(1))
    }

    /// Whether the bot should have answered by `elapsed` seconds into the round.
    pub fn wants_to_answer(&self, seed: u64, question: usize, timer: u64, elapsed: u64) -> bool {
        elapsed >= self.answer_at(seed, question, timer)
    }

    /// Decide an answer from *only* what a normal player can see.
    ///
    /// `view` carries the question text, the options as this bot sees them and
    /// which of those it can press. The bot never learns the answer key: it
    /// matches the option texts against its own knowledge and answers with the
    /// index in its own board.
    pub fn decide(&self, seed: u64, question: usize, view: &BotView<'_>) -> BotDecision {
        if view.options.is_empty() {
            return BotDecision {
                slot: 0,
                confident: false,
                reasoning: "no options",
            };
        }
        // Only options the bot can actually press are candidates.
        let playable: Vec<usize> = view
            .options
            .iter()
            .enumerate()
            .filter(|(index, _)| !view.hidden.contains(index))
            .map(|(index, _)| index)
            .collect();
        if playable.is_empty() {
            return BotDecision {
                slot: 0,
                confident: false,
                reasoning: "every option is hidden",
            };
        }
        // What does this bot believe? `recognise` scores each option against
        // the bot's own memory. It has no access to the answer key.
        let beliefs: Vec<(usize, u8)> = playable
            .iter()
            .map(|index| (*index, self.recognise(view.question, &view.options[*index])))
            .collect();
        let (best_slot, best_score) = beliefs
            .iter()
            .copied()
            .max_by_key(|(slot, score)| (*score, std::cmp::Reverse(*slot)))
            .unwrap_or((playable[0], 0));

        // How far this bot trusts itself *on this question*: the difficulty's
        // band, moved by the temper's spread. That single number is what makes
        // an expert hit more often than an easy bot and what keeps even an
        // expert from being unbeatable.
        let certainty = u32::from(self.certainty(seed, question));
        let trust = (mix(seed ^ 0x5452_5553, u64::from(self.id), question as u64) % 100) as u32;

        if best_score > 0 && trust < certainty {
            return BotDecision {
                slot: best_slot,
                confident: true,
                reasoning: "recognised the answer",
            };
        }
        // No recognition, or not enough nerve to trust it: a real guess among
        // what the bot can press. Seeded, so a replay guesses identically.
        let pick = (mix(seed ^ 0x4755_4553, u64::from(self.id), question as u64)
            % playable.len() as u64) as usize;
        BotDecision {
            slot: playable[pick],
            confident: false,
            reasoning: if best_score > 0 {
                "recognised something but did not trust it, guessed"
            } else {
                "did not know the answer, guessed"
            },
        }
    }

    /// How strongly this bot associates `option` with `question`, 0..=100.
    ///
    /// The knowledge table is the bot's own memory: a set of question/option
    /// pairs it has "learned". It is deliberately *not* the answer key — a bot
    /// can confidently remember the wrong thing, and an unknown question scores
    /// zero for every option, which is what makes a guess a guess.
    fn recognise(&self, question: &str, option: &str) -> u8 {
        let q = normalise(question);
        let o = normalise(option);
        if q.is_empty() || o.is_empty() {
            return 0;
        }
        let mut score = 0u16;
        for (known_question, known_option) in KNOWLEDGE {
            if !q.contains(&normalise(known_question)) {
                continue;
            }
            let known = normalise(known_option);
            if o == known {
                score = score.max(100);
            } else if !known.is_empty() && (o.contains(&known) || known.contains(&o)) {
                score = score.max(70);
            }
        }
        // A weak prior from the shape of the option: numbers and years are
        // recognisable, very long options are usually distractors.
        let digits = o.chars().filter(char::is_ascii_digit).count();
        if digits > 0 && digits == o.len() {
            score = score.saturating_add(8).min(100);
        }
        score.min(100) as u8
    }

    /// Public wire shape. Deliberately identical to a human seat except that it
    /// is marked as a bot, so the client can style it.
    pub fn seating(&self) -> PlayerState {
        let mut state = PlayerState::new(None, self.sid(), self.name.clone());
        state.bot = Some(self.clone());
        state
    }

    /// The public profile the room panel and the bot list show.
    pub fn to_profile_value(&self) -> forgebrain_json::Value {
        forgebrain_json::obj! {
            "id" => self.id,
            "sid" => self.sid(),
            "name" => self.name.clone(),
            "avatar" => self.avatar.clone(),
            "difficulty" => self.difficulty.as_str(),
            "difficulty_title" => self.difficulty.title(),
            "temper" => self.temper.as_str(),
            "temper_title" => self.temper.title(),
            "skill" => self.skill,
            "hesitation" => self.hesitation,
            "wins" => self.wins,
            "losses" => self.losses,
            "matches" => self.matches,
            "accuracy" => self.mean_accuracy(),
            "mean_wait_secs" => self.mean_wait_secs(),
            "bot" => true,
        }
    }
}

/// What a bot may look at when it decides. Built by the session from the
/// public view — there is no field here that holds the answer key.
#[derive(Debug, Clone, Copy)]
pub struct BotView<'a> {
    /// The question text as shown.
    pub question: &'a str,
    /// The options **in this bot's own board order**.
    pub options: &'a [String],
    /// Indexes this bot cannot press (Hint hid them).
    pub hidden: &'a [usize],
}

/// The bot's answer: a slot in its own board, plus why it chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotDecision {
    /// Slot in the bot's own board.
    pub slot: usize,
    /// True when the bot believed it knew the answer.
    pub confident: bool,
    /// Short human-readable reason, for tests and the panel.
    pub reasoning: &'static str,
}

/// A tiny world-knowledge table: (question fragment, the answer the bot
/// "remembers"). It is the bot's private memory, not the game's answer key.
const KNOWLEDGE: [(&str, &str); 14] = [
    ("столица франции", "париж"),
    ("самая длинная река", "нил"),
    ("планет в солнечной", "8"),
    ("войну и мир", "толстой"),
    ("символ золота", "au"),
    ("первого полёта человека", "1961"),
    ("ближайшая к солнцу", "меркурий"),
    ("самая большая планета", "юпитер"),
    ("cargo test", "запускает тесты"),
    ("ownership", "модель владения памятью"),
    ("результата операции", "result"),
    ("файл описывает пакет", "cargo.toml"),
    ("сколько континентов", "6"),
    ("химический элемент с символом o", "кислород"),
];

/// Lowercase, strip punctuation and the question numbering used by the bank.
fn normalise(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut out = String::with_capacity(lowered.len());
    let mut started = false;
    for ch in lowered.chars() {
        if !started && (ch.is_ascii_digit() || ch == '.' || ch.is_whitespace()) {
            // Skip a leading "1. " numbering.
            continue;
        }
        started = true;
        if ch.is_alphanumeric() || ch == '.' || ch == '-' {
            out.push(ch);
        } else if ch == ' ' {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

/// Names a bot may be given, so a lobby does not fill with "bot1..bot20".
pub const NAMES: [&str; 20] = [
    "Ада",
    "Бот",
    "Виктор",
    "Гамма",
    "Дельта",
    "Ева",
    "Джон",
    "Зета",
    "Ирис",
    "Каппа",
    "Лямбда",
    "Мия",
    "Ню",
    "Орион",
    "Пи",
    "Ро",
    "Сигма",
    "Тау",
    "Умбра",
    "Феникс",
];

/// The accuracy a difficulty and temper land on, before the per-question
/// spread.
pub fn band_skill(difficulty: Difficulty, temper: Temper, seed: u64, id: u32) -> u8 {
    let base = i32::from(difficulty.base_accuracy());
    let scaled = base * temper.accuracy_scale() / 100;
    // A tiny seeded offset keeps two bots of the same build from being clones.
    let jitter = (mix(seed, u64::from(id), 0x534b_494c) % 7) as i32 - 3;
    (scaled + jitter).clamp(i32::from(MIN_SKILL), i32::from(MAX_SKILL)) as u8
}

/// The hesitation a difficulty and temper land on, in percent of the timer.
pub fn band_hesitation(difficulty: Difficulty, temper: Temper, seed: u64, id: u64) -> u8 {
    let base = i32::from(difficulty.base_hesitation()) + temper.haste();
    let jitter = (mix(seed ^ 0x4845_5349, id, 0x5441_5445) % 11) as i32 - 5;
    (base + jitter).clamp(8, 95) as u8
}

/// A skill for the `id`-th bot of a room, spread across the allowed band.
pub fn default_skill(seed: u64, id: u32) -> u8 {
    band_skill(Difficulty::Medium, Temper::Versatile, seed, id)
}

/// A hesitation for the `id`-th bot of a room.
pub fn default_hesitation(seed: u64, id: u32) -> u8 {
    band_hesitation(Difficulty::Medium, Temper::Versatile, seed, u64::from(id))
}

/// Deterministic difficulty for the `id`-th bot of a room.
pub fn default_difficulty(seed: u64, id: u32) -> Difficulty {
    Difficulty::ALL[(mix(seed, u64::from(id), 0x4449_4646) % 4) as usize]
}

/// Deterministic temper for the `id`-th bot of a room.
pub fn default_temper(seed: u64, id: u32) -> Temper {
    Temper::ALL[(mix(seed ^ 0x5445_4d50, u64::from(id), 0x4552) % 5) as usize]
}

/// Deterministic name for the `index`-th bot of a room.
pub fn name_for(index: u32) -> String {
    let base = NAMES[(index as usize) % NAMES.len()];
    let round = index as usize / NAMES.len();
    if round == 0 {
        base.to_string()
    } else {
        format!("{base} {}", round + 1)
    }
}

/// xorshift mixing of three inputs into one deterministic value.
fn mix(a: u64, b: u64, c: u64) -> u64 {
    let mut state = a
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(b.wrapping_mul(0xbf58_476d_1ce4_e5b9))
        .wrapping_add(c.wrapping_mul(0x94d0_49bb_1331_11eb))
        | 1;
    state ^= state >> 30;
    state = state.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    state ^= state >> 27;
    state = state.wrapping_mul(0x94d0_49bb_1331_11eb);
    state ^ (state >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_and_hesitation_are_clamped() {
        for difficulty in Difficulty::ALL {
            for temper in Temper::ALL {
                let bot = Bot::new(1, "Тест", difficulty, temper);
                assert!(bot.skill >= MIN_SKILL && bot.skill <= MAX_SKILL);
                assert!(bot.hesitation >= 8 && bot.hesitation <= 95);
            }
        }
    }

    #[test]
    fn a_bot_never_answers_at_the_buzzer_or_before_the_question() {
        for difficulty in Difficulty::ALL {
            for temper in Temper::ALL {
                let mut bot = Bot::new(7, "Тест", difficulty, temper);
                bot.hesitation = 100;
                for question in 0..20 {
                    let at = bot.answer_at(42, question, 30);
                    assert!(at >= 1, "answered instantly");
                    assert!(at < 30, "answered after the buzzer");
                }
            }
        }
    }

    #[test]
    fn answers_are_deterministic() {
        let bot = Bot::new(3, "Тест", Difficulty::Medium, Temper::Calm);
        let options = vec!["A".to_string(), "B".to_string(), "C".to_string()];
        let view = BotView {
            question: "Вопрос",
            options: &options,
            hidden: &[],
        };
        for question in 0..10 {
            assert_eq!(
                bot.answer_at(99, question, 30),
                bot.answer_at(99, question, 30)
            );
            assert_eq!(
                bot.decide(99, question, &view),
                bot.decide(99, question, &view)
            );
        }
    }

    #[test]
    fn the_decision_never_sees_the_answer_key() {
        // The bot is asked the same question with two different option orders
        // and no way to learn the key: it answers the option it recognises,
        // whichever slot that occupies.
        let bot = Bot::new(9, "Тест", Difficulty::Expert, Temper::Analyst);
        let first = vec![
            "Лион".to_string(),
            "Париж".to_string(),
            "Марсель".to_string(),
        ];
        let second = vec![
            "Париж".to_string(),
            "Лион".to_string(),
            "Марсель".to_string(),
        ];
        let one = bot.decide(
            5,
            0,
            &BotView {
                question: "1. Столица Франции?",
                options: &first,
                hidden: &[],
            },
        );
        let two = bot.decide(
            5,
            0,
            &BotView {
                question: "1. Столица Франции?",
                options: &second,
                hidden: &[],
            },
        );
        assert_eq!(first[one.slot], "Париж");
        assert_eq!(second[two.slot], "Париж");
        assert_ne!(one.slot, two.slot, "the slot must follow the board");
    }

    #[test]
    fn a_hidden_option_is_never_pressed() {
        let bot = Bot::new(4, "Тест", Difficulty::Expert, Temper::Analyst);
        let options = vec!["Париж".to_string(), "Лион".to_string()];
        let view = BotView {
            question: "Столица Франции?",
            options: &options,
            hidden: &[0],
        };
        let decision = bot.decide(1, 0, &view);
        assert_eq!(decision.slot, 1, "the bot pressed a hidden option");
    }

    #[test]
    fn an_unknown_question_is_a_guess_not_a_free_answer() {
        let bot = Bot::new(2, "Тест", Difficulty::Expert, Temper::Calm);
        let options = vec!["Альфа".to_string(), "Бета".to_string()];
        let view = BotView {
            question: "Совершенно незнакомый вопрос?",
            options: &options,
            hidden: &[],
        };
        let decision = bot.decide(3, 0, &view);
        assert!(!decision.confident, "the bot claimed to know the unknown");
        assert!(decision.slot < 2);
    }

    #[test]
    fn difficulty_changes_accuracy_over_many_questions() {
        let options = vec!["Париж".to_string(), "Лион".to_string()];
        let view = BotView {
            question: "Столица Франции?",
            options: &options,
            hidden: &[],
        };
        let hits = |difficulty: Difficulty| {
            let bot = Bot::new(1, "Тест", difficulty, Temper::Versatile);
            (0..500)
                .filter(|q| bot.decide(77, *q, &view).slot == 0)
                .count()
        };
        let easy = hits(Difficulty::Easy);
        let expert = hits(Difficulty::Expert);
        assert!(
            expert > easy,
            "difficulty does not change accuracy: {easy} vs {expert}"
        );
    }

    #[test]
    fn tempers_spread_timing_around_the_same_difficulty() {
        let fast = Bot::new(1, "a", Difficulty::Medium, Temper::Fast);
        let calm = Bot::new(2, "b", Difficulty::Medium, Temper::Calm);
        let analytic = Bot::new(3, "c", Difficulty::Medium, Temper::Analyst);
        assert!(
            fast.answer_at(9, 0, 40) <= calm.answer_at(9, 0, 40),
            "a fast bot waited longer than a calm one"
        );
        assert!(
            analytic.answer_at(9, 0, 40) >= fast.answer_at(9, 0, 40),
            "an analyst pressed earlier than a fast bot"
        );
    }

    #[test]
    fn profiles_carry_no_hidden_field() {
        let bot = Bot::new(5, "Тест", Difficulty::Hard, Temper::Risky);
        let profile = bot.to_profile_value();
        assert_eq!(profile.get("bot").as_bool(), Some(true));
        assert_eq!(profile.get("difficulty").as_str(), Some("hard"));
        for leaked in ["correct_index", "answer", "solution", "score"] {
            assert!(profile.get(leaked).is_null(), "the profile leaks {leaked}");
        }
    }

    #[test]
    fn a_seated_bot_is_marked_but_otherwise_a_player() {
        let bot = Bot::new(4, "Ада", Difficulty::Easy, Temper::Calm);
        let seat = bot.seating();
        assert_eq!(seat.sid, "bot:4");
        assert_eq!(seat.name, "Ада");
        assert!(seat.bot.is_some());
        assert_eq!(seat.user_id, None);
        assert_eq!(seat.score, 0);
    }

    #[test]
    fn avatars_are_from_the_safe_set() {
        for id in 0..40 {
            let bot = Bot::seeded(id, "x", 1234, Difficulty::Medium, Temper::Calm);
            assert!(
                AVATARS.contains(&bot.avatar.as_str()),
                "a bot wore an avatar outside the safe set"
            );
        }
    }

    #[test]
    fn names_stay_unique_past_the_palette() {
        let first = name_for(0);
        let wrap = name_for(NAMES.len() as u32);
        assert_ne!(first, wrap);
        assert!(wrap.contains('2'));
    }
}
