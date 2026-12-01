//! Bots: synthetic players that fill a room so nobody has to play alone.
//!
//! A bot is a real [`PlayerState`] in every way that matters to the game — it
//! takes a seat, scores, appears in the standings and can be hit by powers. What
//! it does not have is a socket. The room clock asks [`Bot::wants_to_answer`]
//! once a second and, when the answer is yes, calls the same
//! [`Session::answer`] a human would.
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

/// Everything that makes one bot behave the way it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bot {
    /// Stable per-room identity; also the seat id (`bot:<n>`).
    pub id: u32,
    /// Display name, shown to everyone as a normal player.
    pub name: String,
    /// Chance of answering correctly, in percent.
    pub skill: u8,
    /// How late in the round the bot answers, as a fraction of the timer in
    /// percent: 0 answers immediately, 100 answers at the buzzer.
    pub hesitation: u8,
}

impl Bot {
    /// A bot with `id`, named `name`, clamped into the supported ranges.
    pub fn new(id: u32, name: impl Into<String>, skill: u8, hesitation: u8) -> Self {
        Self {
            id,
            name: name.into(),
            skill: skill.clamp(MIN_SKILL, MAX_SKILL),
            hesitation: hesitation.min(100),
        }
    }

    /// The seat id this bot occupies.
    pub fn sid(&self) -> String {
        format!("bot:{}", self.id)
    }

    /// Whether this bot answers correctly, decided from the seed.
    ///
    /// `question` separates rounds, so a bot does not make the same call twice.
    pub fn is_right(&self, seed: u64, question: usize) -> bool {
        let roll = mix(seed, u64::from(self.id), question as u64) % 100;
        roll < u64::from(self.skill)
    }

    /// The second of the round, out of `timer`, at which this bot answers.
    ///
    /// Always at least 1, so a bot never answers before the question is visible,
    /// and strictly below the timer, so it never answers after the buzzer.
    pub fn answer_at(&self, seed: u64, question: usize, timer: u64) -> u64 {
        let span = timer.max(2) - 1;
        let fraction = u64::from(self.hesitation).min(100);
        let base = span * fraction / 100;
        // A little per-round jitter so several bots do not move in lockstep.
        let jitter = mix(seed ^ 0x9e37_79b9, u64::from(self.id), question as u64) % 3;
        (base + jitter).clamp(1, timer.saturating_sub(1).max(1))
    }

    /// Whether the bot should have answered by `elapsed` seconds into the round.
    pub fn wants_to_answer(&self, seed: u64, question: usize, timer: u64, elapsed: u64) -> bool {
        elapsed >= self.answer_at(seed, question, timer)
    }

    /// The option slot to pick, given how many options the question has.
    ///
    /// `correct` is used only when [`Bot::is_right`] says so; otherwise the bot
    /// picks a wrong slot deterministically.
    pub fn choose(&self, seed: u64, question: usize, options: usize, correct: usize) -> usize {
        if options == 0 {
            return 0;
        }
        if self.is_right(seed, question) {
            return correct.min(options - 1);
        }
        // Walk from a seeded offset to the first slot that is not the answer, so
        // a wrong bot is never accidentally right.
        let start = (mix(seed, u64::from(self.id) ^ 0x51ed_2701, question as u64) % options as u64)
            as usize;
        for step in 0..options {
            let slot = (start + step) % options;
            if slot != correct {
                return slot;
            }
        }
        0
    }

    /// Public wire shape. Deliberately identical to a human seat except that it
    /// is marked as a bot, so the client can style it.
    pub fn seating(&self) -> PlayerState {
        let mut state = PlayerState::new(None, self.sid(), self.name.clone());
        state.bot = Some(self.clone());
        state
    }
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

/// A skill for the `id`-th bot of a room, spread across the allowed band.
pub fn default_skill(seed: u64, id: u32) -> u8 {
    let span = u64::from(MAX_SKILL - MIN_SKILL);
    (u64::from(MIN_SKILL) + mix(seed, u64::from(id), 0x5bf0_3635) % (span + 1)) as u8
}

/// A hesitation for the `id`-th bot of a room, between 20 and 80 percent so a
/// bot neither races a human nor always waits for the buzzer.
pub fn default_hesitation(seed: u64, id: u32) -> u8 {
    (20 + mix(seed ^ 0x2545_f491, u64::from(id), 0x1234_5678) % 61) as u8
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
        let bot = Bot::new(1, "Тест", 0, 200);
        assert_eq!(bot.skill, MIN_SKILL);
        assert_eq!(bot.hesitation, 100);
        let bot = Bot::new(1, "Тест", 255, 0);
        assert_eq!(bot.skill, MAX_SKILL);
    }

    #[test]
    fn a_bot_never_answers_at_the_buzzer_or_before_the_question() {
        for hesitation in [0, 25, 50, 99, 100] {
            let bot = Bot::new(7, "Тест", 50, hesitation);
            for question in 0..20 {
                let at = bot.answer_at(42, question, 30);
                assert!(at >= 1, "answered instantly");
                assert!(at < 30, "answered after the buzzer");
            }
        }
    }

    #[test]
    fn answers_are_deterministic() {
        let bot = Bot::new(3, "Тест", 60, 50);
        for question in 0..10 {
            assert_eq!(
                bot.answer_at(99, question, 30),
                bot.answer_at(99, question, 30)
            );
            assert_eq!(
                bot.choose(99, question, 4, 2),
                bot.choose(99, question, 4, 2)
            );
        }
    }

    #[test]
    fn a_wrong_bot_never_picks_the_right_slot() {
        // Skill 0 is clamped to MIN_SKILL, so use a bot that always misses by
        // asking for the wrong branch directly through choose on a low skill.
        let bot = Bot::new(11, "Тест", MIN_SKILL, 50);
        for question in 0..200 {
            if bot.is_right(5, question) {
                continue;
            }
            let slot = bot.choose(5, question, 4, 2);
            assert_ne!(slot, 2, "a wrong answer picked the correct slot");
            assert!(slot < 4);
        }
    }

    #[test]
    fn skill_is_respected_over_many_questions() {
        let bot = Bot::new(9, "Тест", 80, 50);
        let hits = (0..1_000).filter(|q| bot.is_right(1234, *q)).count();
        // 80% of 1000 is 800; allow a generous band for the hash.
        assert!((700..900).contains(&hits), "skill drifted: {hits}");
    }

    #[test]
    fn names_stay_unique_past_the_palette() {
        let first = name_for(0);
        let wrap = name_for(NAMES.len() as u32);
        assert_ne!(first, wrap);
        assert!(wrap.contains('2'));
    }

    #[test]
    fn a_seated_bot_is_marked_but_otherwise_a_player() {
        let bot = Bot::new(4, "Ада", 50, 50);
        let seat = bot.seating();
        assert_eq!(seat.sid, "bot:4");
        assert_eq!(seat.name, "Ада");
        assert!(seat.bot.is_some());
        assert_eq!(seat.user_id, None);
        assert_eq!(seat.score, 0);
    }
}
