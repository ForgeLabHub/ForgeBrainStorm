//! Owner console: the tool set an owner can run directly or through the AI.
//!
//! Two kinds of tools live here. Read-only ones (`room_state`, `list_files`,
//! `read_file`) run immediately so the model can look around before it plans.
//! Mutating ones never run on the model's word alone: they come back as a
//! [`Step`], the owner confirms the list, and only then is anything applied.
//! Every applied step is audited by the caller.

pub mod ai;
pub mod files;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::domain::mode::GameMode;
use crate::domain::room::{Room, RoomState};
use crate::AppState;

/// Most steps one plan may carry. A model that wants forty edits is guessing.
pub const MAX_STEPS: usize = 8;
/// Longest owner prompt accepted.
pub const MAX_PROMPT_CHARS: usize = 2000;
/// Longest free-text argument (announcement, question, topic).
pub const MAX_TEXT_CHARS: usize = 500;

/// One proposed change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub tool: String,
    #[serde(default)]
    pub args: Value,
    #[serde(default)]
    pub note: String,
}

impl Step {
    /// One line the owner reads before confirming.
    pub fn summary(&self) -> String {
        let arg = |key: &str| self.args[key].as_str().unwrap_or_default().to_string();
        match self.tool.as_str() {
            "set_score" => format!("{} → {} очков", arg("player"), self.args["score"]),
            "set_lives" => format!("{} → {} жизней", arg("player"), self.args["lives"]),
            "kick" => format!("выгнать {}", arg("player")),
            "mute_player" => format!(
                "{} {}",
                if self.args["muted"].as_bool().unwrap_or(true) {
                    "заглушить"
                } else {
                    "разглушить"
                },
                arg("player")
            ),
            "announce" => format!("объявление: {}", arg("text")),
            "set_topic" => format!("тема → {}", arg("topic")),
            "set_mode" => format!("режим → {}", arg("mode")),
            "set_timer" => format!("таймер → {} с", self.args["seconds"]),
            "ask_question" => format!("новый вопрос: {}", arg("question")),
            "next_question" => "следующий вопрос".to_string(),
            "end_game" => "завершить игру".to_string(),
            "write_file" => format!(
                "записать {} ({} символов)",
                arg("path"),
                self.args["content"].as_str().map(str::len).unwrap_or(0)
            ),
            "patch_file" => format!("правка {}", arg("path")),
            "restore_backup" => format!("откатить бэкап {}", arg("backup")),
            other => format!("{other} {}", self.args),
        }
    }

    /// Human-readable preview shown next to the confirm button.
    pub fn preview(&self) -> Value {
        match self.tool.as_str() {
            "write_file" => json!({
                "path": self.args["path"],
                "bytes": self.args["content"].as_str().map(str::len).unwrap_or(0),
                "head": self.args["content"].as_str().unwrap_or_default().chars().take(240).collect::<String>(),
            }),
            "patch_file" => json!({
                "path": self.args["path"],
                "search": self.args["search"].as_str().unwrap_or_default().chars().take(200).collect::<String>(),
                "replace": self.args["replace"].as_str().unwrap_or_default().chars().take(200).collect::<String>(),
            }),
            _ => json!({"args": self.args}),
        }
    }
}

/// Tools the model may run without asking.
pub fn is_read_only(tool: &str) -> bool {
    matches!(tool, "room_state" | "list_files" | "read_file")
}

/// Tool catalogue handed to the model, and shown in the console help.
pub fn catalog() -> Value {
    json!([
        {"tool": "room_state", "read_only": true, "args": {}, "help": "Текущее состояние комнаты: тема, режим, вопрос, игроки, чат."},
        {"tool": "list_files", "read_only": true, "args": {"path": "каталог относительно корня"}, "help": "Список файлов проекта."},
        {"tool": "read_file", "read_only": true, "args": {"path": "файл относительно корня"}, "help": "Прочитать файл проекта."},
        {"tool": "set_score", "args": {"player": "имя игрока", "score": 0}, "help": "Поставить игроку очки."},
        {"tool": "set_lives", "args": {"player": "имя", "lives": 3}, "help": "Поставить жизни."},
        {"tool": "kick", "args": {"player": "имя", "reason": "необязательно"}, "help": "Убрать игрока из комнаты."},
        {"tool": "mute_player", "args": {"player": "имя", "muted": true}, "help": "Заглушить или разглушить чат игрока."},
        {"tool": "announce", "args": {"text": "текст"}, "help": "Объявление всем в комнате."},
        {"tool": "set_topic", "args": {"topic": "тема"}, "help": "Сменить тему комнаты."},
        {"tool": "set_mode", "args": {"mode": "classic|lives|sudden|team|sandbox"}, "help": "Сменить режим."},
        {"tool": "set_timer", "args": {"seconds": 30}, "help": "Длительность вопроса в секундах."},
        {"tool": "ask_question", "args": {"question": "текст", "options": ["a", "b"], "correct_index": 0}, "help": "Заменить текущий вопрос."},
        {"tool": "next_question", "args": {}, "help": "Показать ответ и перейти дальше."},
        {"tool": "end_game", "args": {}, "help": "Завершить игру и показать итоги."},
        {"tool": "write_file", "args": {"path": "путь", "content": "содержимое"}, "help": "Записать файл проекта (с бэкапом)."},
        {"tool": "patch_file", "args": {"path": "путь", "search": "что заменить", "replace": "на что"}, "help": "Заменить фрагмент файла."},
        {"tool": "restore_backup", "args": {"backup": "id"}, "help": "Вернуть файл из бэкапа."}
    ])
}

/// Resolve a name, login or sid to the player's socket id. Names are what the
/// owner and the model actually know, sids are what the room is keyed by.
fn find_sid(room: &Room, needle: &str) -> Option<String> {
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    room.players
        .values()
        .find(|player| {
            player.sid.to_lowercase() == needle
                || player.display_name.to_lowercase() == needle
                || player.username.to_lowercase() == needle
        })
        .map(|player| player.sid.clone())
}

fn broadcast(room: &Room, event: Value) {
    let _ = room.tx.send(event.to_string());
}

fn settings_event(room: &Room) -> Value {
    json!({
        "type": "settings_updated",
        "data": {
            "topic": room.settings.topic,
            "mode": room.settings.mode.as_str(),
            "difficulty": room.settings.difficulty,
            "question_count": room.settings.question_count,
            "timer_secs": room.settings.timer_secs,
        }
    })
}

fn text_arg(step: &Step, key: &str) -> Result<String, String> {
    let raw = step.args[key].as_str().unwrap_or_default().trim();
    if raw.is_empty() {
        return Err(format!("Не указан параметр «{key}»"));
    }
    if raw.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("«{key}» длиннее {MAX_TEXT_CHARS} символов"));
    }
    Ok(raw.to_string())
}

/// Room snapshot for the model: small enough to fit in a prompt.
pub fn room_snapshot(room: &Room) -> Value {
    let players: Vec<Value> = room
        .players
        .values()
        .map(|player| {
            json!({
                "name": player.display_name,
                "score": player.score,
                "lives": player.lives,
                "spectator": player.is_spectator,
                "ghost": player.ghost,
                "owner": player.is_owner,
                "cheat": player.is_cheat,
                "disconnected": player.is_disconnected(),
            })
        })
        .collect();
    let question = room.questions.get(room.current_q).cloned();
    json!({
        "code": room.code,
        "state": room.state,
        "topic": room.settings.topic,
        "mode": room.settings.mode.as_str(),
        "timer_secs": room.settings.timer_secs,
        "question_index": room.current_q,
        "question": question,
        "players": players,
    })
}

/// Run a step. Read-only steps run on their own; everything else is applied
/// only after the owner confirmed the plan.
pub async fn execute(state: &AppState, code: &str, step: &Step) -> Result<Value, String> {
    match step.tool.as_str() {
        "list_files" => state
            .vault
            .list(step.args["path"].as_str().unwrap_or_default()),
        "read_file" => state
            .vault
            .read(step.args["path"].as_str().unwrap_or_default()),
        "write_file" => {
            let path = text_arg(step, "path")?;
            let content = step.args["content"]
                .as_str()
                .ok_or("Не указан параметр «content»")?;
            state.vault.write(&path, content)
        }
        "patch_file" => {
            let path = text_arg(step, "path")?;
            let search = text_arg(step, "search")?;
            let replace = step.args["replace"].as_str().ok_or("Не указан «replace»")?;
            state.vault.patch(&path, &search, replace)
        }
        "restore_backup" => {
            let backup = text_arg(step, "backup")?;
            state.vault.restore(&backup)
        }
        "room_state" => {
            let room = state
                .rooms
                .get_arc(code)
                .ok_or_else(|| "Комната не найдена".to_string())?;
            let room = room.read();
            Ok(room_snapshot(&room))
        }
        other => room_action(state, code, other, step).await,
    }
}

async fn room_action(
    state: &AppState,
    code: &str,
    tool: &str,
    step: &Step,
) -> Result<Value, String> {
    let room = state
        .rooms
        .get_arc(code)
        .ok_or_else(|| "Комната не найдена".to_string())?;

    match tool {
        "set_score" => {
            let needle = text_arg(step, "player")?;
            let score = step.args["score"]
                .as_i64()
                .ok_or("Не указан параметр «score»")?
                .clamp(0, 1_000_000);
            let mut room = room.write();
            let sid = find_sid(&room, &needle).ok_or("Игрок не в комнате")?;
            let player = room.players.get_mut(&sid).ok_or("Игрок не в комнате")?;
            let name = player.display_name.clone();
            player.score = score;
            room.touch();
            crate::ws::broadcast_players(&room);
            Ok(json!({"player": name, "score": score}))
        }
        "set_lives" => {
            let needle = text_arg(step, "player")?;
            let lives = step.args["lives"]
                .as_u64()
                .ok_or("Не указан параметр «lives»")?
                .min(9) as u8;
            let mut room = room.write();
            let sid = find_sid(&room, &needle).ok_or("Игрок не в комнате")?;
            let player = room.players.get_mut(&sid).ok_or("Игрок не в комнате")?;
            let name = player.display_name.clone();
            player.lives = lives;
            if lives > 0 {
                player.is_spectator = false;
            }
            room.touch();
            crate::ws::broadcast_players(&room);
            Ok(json!({"player": name, "lives": lives}))
        }
        "kick" => {
            let needle = text_arg(step, "player")?;
            let reason = step.args["reason"]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .unwrap_or("Владелец убрал вас из комнаты")
                .to_string();
            let mut room = room.write();
            let sid = find_sid(&room, &needle).ok_or("Игрок не в комнате")?;
            let name = room
                .players
                .get(&sid)
                .map(|player| player.display_name.clone())
                .unwrap_or_default();
            if let Some(player) = room.players.remove(&sid) {
                if let Some(outbox) = player.outbox {
                    let _ = outbox
                        .send(json!({"type": "kicked", "data": {"message": reason}}).to_string());
                }
            }
            room.touch();
            crate::ws::broadcast_players(&room);
            Ok(json!({"player": name}))
        }
        "mute_player" => {
            let needle = text_arg(step, "player")?;
            let muted = step.args["muted"].as_bool().unwrap_or(true);
            let mut room = room.write();
            let sid = find_sid(&room, &needle).ok_or("Игрок не в комнате")?;
            let player = room.players.get_mut(&sid).ok_or("Игрок не в комнате")?;
            let name = player.display_name.clone();
            player.muted = muted;
            room.touch();
            crate::ws::broadcast_players(&room);
            Ok(json!({"player": name, "muted": muted}))
        }
        "announce" => {
            let text = text_arg(step, "text")?;
            let room = room.read();
            broadcast(
                &room,
                json!({"type": "announcement", "data": {"message": text}}),
            );
            Ok(json!({"announced": text}))
        }
        "set_topic" => {
            let topic = text_arg(step, "topic")?;
            let mut room = room.write();
            room.settings.topic = topic.clone();
            room.touch();
            let event = settings_event(&room);
            broadcast(&room, event);
            Ok(json!({"topic": topic}))
        }
        "set_mode" => {
            let raw = text_arg(step, "mode")?;
            let mode = GameMode::parse(&raw).ok_or_else(|| format!("Неизвестный режим «{raw}»"))?;
            let mut room = room.write();
            room.settings.mode = mode;
            room.touch();
            let event = settings_event(&room);
            broadcast(&room, event);
            Ok(json!({"mode": mode.as_str()}))
        }
        "set_timer" => {
            let seconds = step.args["seconds"]
                .as_u64()
                .ok_or("Не указан параметр «seconds»")?
                .clamp(5, 300);
            let mut room = room.write();
            room.settings.timer_secs = seconds;
            if room.state == RoomState::Playing {
                room.deadline =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(seconds));
            }
            room.touch();
            let event = settings_event(&room);
            broadcast(&room, event);
            Ok(json!({"seconds": seconds}))
        }
        "ask_question" => {
            let text = text_arg(step, "question")?;
            let options: Vec<String> = step.args["options"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(|text| text.trim().to_string()))
                        .filter(|text| !text.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let correct = step.args["correct_index"].as_u64().unwrap_or(0) as usize;
            let mut room = room.write();
            if !room.rewrite_question(text.clone(), options.clone(), correct) {
                return Err(
                    "Вопрос не принят: нужно от 2 вариантов и корректный correct_index".into(),
                );
            }
            room.touch();
            if let Some(event) = crate::ws::question_event(&room) {
                let _ = room.tx.send(event);
            }
            crate::ws::broadcast_players(&room);
            Ok(json!({"question": text, "options": options, "correct_index": correct}))
        }
        "next_question" => {
            drop(room);
            crate::ws::skip_question(state, code)
                .await
                .map_err(str::to_string)?;
            Ok(json!({"advanced": true}))
        }
        "end_game" => {
            drop(room);
            crate::ws::finish_game(state, code)
                .await
                .map_err(str::to_string)?;
            Ok(json!({"finished": true}))
        }
        other => Err(format!("Неизвестный инструмент «{other}»")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lookup_tools_run_without_confirmation() {
        assert!(is_read_only("room_state"));
        assert!(is_read_only("read_file"));
        assert!(!is_read_only("write_file"));
        assert!(!is_read_only("kick"));
    }

    #[test]
    fn the_catalogue_describes_every_tool() {
        let tools = catalog();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["tool"].as_str())
            .collect();
        for expected in [
            "room_state",
            "list_files",
            "read_file",
            "set_score",
            "kick",
            "announce",
            "ask_question",
            "end_game",
            "write_file",
            "patch_file",
        ] {
            assert!(names.contains(&expected), "{expected} missing");
        }
    }

    #[test]
    fn a_step_summarises_itself_for_the_confirm_card() {
        let step = Step {
            tool: "set_score".into(),
            args: json!({"player": "Аня", "score": 500}),
            note: String::new(),
        };
        assert_eq!(step.summary(), "Аня → 500 очков");

        let write = Step {
            tool: "write_file".into(),
            args: json!({"path": "src/app.js", "content": "abc"}),
            note: String::new(),
        };
        assert_eq!(write.summary(), "записать src/app.js (3 символов)");
        assert_eq!(write.preview()["head"], "abc");
    }

    #[test]
    fn a_step_without_arguments_is_rejected_by_the_text_helper() {
        let step = Step {
            tool: "announce".into(),
            args: json!({}),
            note: String::new(),
        };
        assert!(text_arg(&step, "text").is_err());
    }
}
