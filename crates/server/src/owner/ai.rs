//! The owner's AI console.
//!
//! The model gets the room state and the tool catalogue, and answers with a
//! short explanation plus the calls it wants to make. Read-only calls are run
//! immediately so the model can look at the code or the room before deciding;
//! everything that changes state comes back as a plan the owner has to confirm.

use serde_json::{json, Value};

use crate::owner::{catalog, is_read_only, Step, MAX_PROMPT_CHARS, MAX_STEPS};
use crate::AppState;

/// How many model round-trips one prompt may take (look around, then answer).
const MAX_ROUNDS: usize = 3;
/// Token ceiling for a console answer.
const MAX_TOKENS: usize = 1500;

/// A plan waiting for the owner's confirmation.
#[derive(Debug, Clone)]
pub struct Plan {
    pub reply: String,
    /// Steps that change something; they have not run yet.
    pub steps: Vec<Step>,
    /// Read-only calls already executed, kept for the transcript.
    pub inspected: Vec<Value>,
}

impl Plan {
    pub fn to_json(&self, id: u64) -> Value {
        json!({
            "id": id,
            "reply": self.reply,
            "steps": self.steps.iter().map(|step| json!({
                "tool": step.tool,
                "args": step.args,
                "note": step.note,
                "summary": step.summary(),
                "preview": step.preview(),
            })).collect::<Vec<_>>(),
            "inspected": self.inspected,
        })
    }
}

fn system_prompt() -> String {
    format!(
        "Ты — консоль владельца викторины BrainStorm. Отвечай по-русски, коротко и по делу.\n\
         Верни СТРОГО один JSON-объект:\n\
         {{\"reply\": \"текст для владельца\", \"steps\": [{{\"tool\": \"имя\", \"args\": {{}}, \"note\": \"зачем\"}}]}}\n\
         Правила:\n\
         - На вопрос («кто в комнате?», «какие настройки?», «что в файле?») отвечай готовым ответом \
         в reply по данным из «Состояние» или после read-only вызова, а steps оставляй пустым.\
         - Никогда не предлагай шаг, который только показывает информацию: для этого есть reply.\
         - Меняй игру, очки, файлы только через steps и только инструментами из списка; в reply \
         одной строкой объясни, что сделаешь.\n\
         - Не выдумывай данные: если чего-то нет в состоянии, вызови room_state или read_file.\n\
         - Если запрос непонятен, верни пустой steps и переспроси в reply.\n\
         Инструменты: {}",
        catalog()
    )
}

/// Ask the model for a plan. Read-only calls loop back automatically.
pub async fn plan(state: &AppState, code: &str, prompt: &str) -> Result<Plan, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("Пустой запрос".into());
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(format!("Запрос длиннее {MAX_PROMPT_CHARS} символов"));
    }

    let snapshot = {
        let room = state
            .rooms
            .get_arc(code)
            .ok_or_else(|| "Комната не найдена".to_string())?;
        let room = room.read();
        crate::owner::room_snapshot(&room)
    };

    let mut transcript = format!(
        "Комната: {}\nСостояние: {}\nЗапрос владельца: {prompt}",
        code,
        serde_json::to_string(&snapshot).unwrap_or_default()
    );
    let mut inspected = Vec::new();

    for _ in 0..MAX_ROUNDS {
        let raw = state
            .ai_router
            .complete(&system_prompt(), &transcript, MAX_TOKENS)
            .await
            .map_err(|error| format!("ИИ недоступен: {error}"))?;
        let parsed = parse_answer(&raw)?;

        let mut pending: Vec<Step> = Vec::new();
        let mut results: Vec<String> = Vec::new();
        for step in parsed.steps {
            if is_read_only(&step.tool) {
                match crate::owner::execute(state, code, &step).await {
                    Ok(value) => {
                        inspected
                            .push(json!({"tool": step.tool, "args": step.args, "result": value}));
                        results.push(format!(
                            "{} → {}",
                            step.tool,
                            serde_json::to_string(&inspected.last().unwrap()["result"])
                                .unwrap_or_default()
                        ));
                    }
                    Err(error) => results.push(format!("{} → ошибка: {error}", step.tool)),
                }
            } else {
                pending.push(step);
            }
        }

        if results.is_empty() || !pending.is_empty() {
            if pending.is_empty() && parsed.reply.trim().is_empty() {
                return Err("ИИ ничего не ответил".into());
            }
            return Ok(Plan {
                reply: parsed.reply,
                steps: pending,
                inspected,
            });
        }

        // Only lookups were requested: hand the results back and let the model
        // finish its thought.
        transcript.push_str(&format!(
            "\n\nРезультаты инструментов:\n{}\nПродолжай и верни JSON с итоговыми steps.",
            results.join("\n")
        ));
    }

    Err("ИИ не смог закончить план за отведённые шаги".into())
}

struct ParsedAnswer {
    reply: String,
    steps: Vec<Step>,
}

/// Pull the JSON object out of a model answer. Models like to wrap it in
/// fences or add a sentence before it, so the first balanced object wins.
fn parse_answer(raw: &str) -> Result<ParsedAnswer, String> {
    let cleaned = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```");
    let start = cleaned.find('{').ok_or("ИИ вернул не JSON")?;
    let slice = &cleaned[start..];
    let value: Value = serde_json::from_str(slice)
        .or_else(|_| {
            let end = slice.rfind('}').ok_or(())?;
            serde_json::from_str(&slice[..=end]).map_err(|_| ())
        })
        .map_err(|_| "ИИ вернул не JSON".to_string())?;

    let reply = value["reply"]
        .as_str()
        .or_else(|| value["message"].as_str())
        .unwrap_or_default()
        .trim()
        .to_string();

    let raw_steps = value["steps"]
        .as_array()
        .or_else(|| value["actions"].as_array())
        .or_else(|| value["calls"].as_array())
        .cloned()
        .unwrap_or_default();

    let known: Vec<String> = catalog()
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool["tool"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut steps = Vec::new();
    for raw_step in raw_steps.into_iter().take(MAX_STEPS) {
        let Some(tool) = raw_step["tool"]
            .as_str()
            .or_else(|| raw_step["name"].as_str())
        else {
            continue;
        };
        if !known.iter().any(|known| known == tool) {
            continue;
        }
        let args = if raw_step["args"].is_null() {
            raw_step["arguments"].clone()
        } else {
            raw_step["args"].clone()
        };
        let args = if args.is_null() { json!({}) } else { args };
        // Some models send the arguments as a JSON string.
        let args = match args {
            Value::String(text) => serde_json::from_str(&text).unwrap_or_else(|_| json!({})),
            other => other,
        };
        steps.push(Step {
            tool: tool.to_string(),
            args,
            note: raw_step["note"].as_str().unwrap_or_default().to_string(),
        });
    }

    Ok(ParsedAnswer { reply, steps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_json_answer_is_parsed() {
        let parsed = parse_answer(
            r#"{"reply": "ставлю очки", "steps": [{"tool": "set_score", "args": {"player": "Аня", "score": 100}}]}"#,
        )
        .expect("parsed");
        assert_eq!(parsed.reply, "ставлю очки");
        assert_eq!(parsed.steps.len(), 1);
        assert_eq!(parsed.steps[0].tool, "set_score");
        assert_eq!(parsed.steps[0].args["score"], 100);
    }

    #[test]
    fn a_fenced_answer_with_chatter_is_still_parsed() {
        let parsed =
            parse_answer("Конечно!\n```json\n{\"reply\": \"ок\", \"steps\": []}\n```\nГотово.")
                .expect("parsed");
        assert_eq!(parsed.reply, "ок");
        assert!(parsed.steps.is_empty());
    }

    #[test]
    fn unknown_tools_are_dropped() {
        let parsed = parse_answer(
            r#"{"reply": "", "steps": [{"tool": "rm_rf", "args": {}}, {"tool": "kick", "args": {"player": "Боб"}}]}"#,
        )
        .expect("parsed");
        assert_eq!(parsed.steps.len(), 1);
        assert_eq!(parsed.steps[0].tool, "kick");
    }

    #[test]
    fn arguments_sent_as_a_string_are_decoded() {
        let parsed = parse_answer(
            r#"{"reply": "", "steps": [{"tool": "announce", "arguments": "{\"text\": \"привет\"}"}]}"#,
        )
        .expect("parsed");
        assert_eq!(parsed.steps[0].args["text"], "привет");
    }

    #[test]
    fn steps_are_capped() {
        let steps: Vec<String> = (0..20)
            .map(|index| format!(r#"{{"tool": "announce", "args": {{"text": "n{index}"}}}}"#))
            .collect();
        let raw = format!(r#"{{"reply": "", "steps": [{}]}}"#, steps.join(","));
        let parsed = parse_answer(&raw).expect("parsed");
        assert_eq!(parsed.steps.len(), MAX_STEPS);
    }

    #[test]
    fn a_non_json_answer_is_an_error() {
        assert!(parse_answer("я не знаю").is_err());
    }
}
