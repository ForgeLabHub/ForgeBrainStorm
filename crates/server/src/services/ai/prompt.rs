//! The question prompt shared by every provider.
//!
//! Each provider used to carry its own wording, so a fix to one of them never
//! reached the others. The rules below are what separates a playable quiz from
//! a list of trivia stubs: one defensible answer, options that cannot be told
//! apart by length or grammar, and a correct index that is not always first.

use super::GenerationRequest;

/// Rules the model has to follow, independent of topic and difficulty.
const HOUSE_RULES: &str = "\n\
Требования к вопросам:\n\
1. В каждом вопросе ровно один бесспорно правильный ответ; остальные варианты — \n\
   правдоподобные, но однозначно неверные. Никаких \"оба варианта верны\", \n\
   \"всё перечисленное\", \"ничего из перечисленного\".\n\
2. Вопрос — одно короткое предложение (до 120 символов), без отрицаний и без \n\
   подсказки в формулировке. Он должен читаться вслух за пару секунд.\n\
3. Варианты ответа — 1–4 слова, примерно одной длины и одного стиля, без \n\
   нумерации и без \"а)\", \"б)\". Регистр — с заглавной буквы только у имён.\n\
4. Все вопросы разные по смыслу: не переспрашивай одно и то же другими словами \n\
   и не повторяй варианты из соседних вопросов.\n\
5. Разнообразь типы: факт, дата/число, определение, \"кто/что это\", причина и \n\
   следствие, узнавание по описанию. Не более двух вопросов одного типа подряд.\n\
6. correct_index — это индекс правильного варианта в options (с нуля). \n\
   Распределяй его по всем позициям: не ставь правильный ответ первым чаще, \n\
   чем в четверти вопросов.\n\
7. explanation — одно предложение с проверяемым фактом, 10–20 слов. \n\
   hint — 3–8 слов, намекает, но не называет ответ.\n\
8. Язык — русский, если тема не требует иного. Единицы измерения, имена и \n\
   названия — в общепринятом написании.\n\
9. Не выдумывай факты. Если не уверен в ответе — выбери другой вопрос по теме.\n";

fn difficulty_rule(difficulty: &str) -> &'static str {
    match difficulty {
        "easy" => "Лёгкий уровень: ответ знает любой взрослый без подготовки.",
        "hard" => "Сложный уровень: нужны точные знания, но не узкоспециальные.",
        _ => "Средний уровень: ответ требует интереса к теме, но не экспертизы.",
    }
}

/// Build the user prompt for `request`.
pub fn question_set(request: &GenerationRequest) -> String {
    let options = request.num_options.max(2);
    format!(
        "Ты — автор вопросов для живой викторины, в которую играют компанией с телефонов.\n\
Составь {count} вопросов по теме «{topic}». {difficulty}\n\
Каждый вопрос имеет ровно {options} варианта ответа.\n\
{HOUSE_RULES}\n\
Ответ — только JSON-объект без markdown-обёрток и без текста до или после него:\n\
{{\n\
  \"questions\": [\n\
    {{\n\
      \"question\": \"текст вопроса\",\n\
      \"options\": [\"вариант 1\", \"вариант 2\"],\n\
      \"correct_index\": 1,\n\
      \"explanation\": \"одно предложение с фактом\",\n\
      \"hint\": \"короткая подсказка\"\n\
    }}\n\
  ]\n\
}}\n\
Проверь перед ответом: длина options равна {options} у каждого вопроса, \n\
correct_index в пределах 0..{last}, вопросы не повторяются.\n",
        count = request.count,
        topic = request.topic,
        difficulty = difficulty_rule(&request.difficulty),
        options = options,
        last = options - 1,
        HOUSE_RULES = HOUSE_RULES,
    )
}
