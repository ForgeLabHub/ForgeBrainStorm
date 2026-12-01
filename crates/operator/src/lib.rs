//! Owner AI operator: a real tool registry with approvals, not a chat toy.
//!
//! The operator is the only component allowed to turn a language-model answer
//! into a platform action, so the safety boundary lives here and not in the
//! prompt:
//!
//! 1. A tool call is parsed and validated against the registry ([`ToolRegistry::lookup`]).
//! 2. The caller's [`Principal`](forgebrain_permissions::Principal) must hold
//!    the tool's capability.
//! 3. Read-only tools execute immediately and are audited.
//! 4. Mutating tools never execute on the first call: they produce an
//!    [`Approval`] bound to the *exact* canonicalised arguments. Executing the
//!    action requires that approval id, a matching argument digest, an
//!    unexpired deadline and a single use.
//!
//! A model that emits a tool call with different arguments than the ones the
//! owner approved cannot use the approval: the digest is compared byte for
//! byte on the canonical JSON. There is no "approve everything for the
//! session" switch; approvals are always per action.
//!
//! The registry is exposed over MCP-shaped JSON-RPC (`tools/list`,
//! `tools/call`) by the server, so an external MCP client sees the same
//! schemas the in-app operator uses.

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::collections::{BTreeMap, HashMap};

use forgebrain_json::{obj, Value};
use forgebrain_permissions::{Capability, Principal};

/// Whether a tool needs an approval before it may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    /// Reads state only. No approval, always audited.
    ReadOnly,
    /// Changes platform state. Requires an approval bound to its arguments.
    Mutating,
}

impl Risk {
    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Risk::ReadOnly => "read_only",
            Risk::Mutating => "mutating",
        }
    }
}

/// A tool declared in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    /// Stable name used by the model and the MCP client.
    pub name: &'static str,
    /// One-line description shown in the operator UI and in `tools/list`.
    pub description: &'static str,
    /// Capability required to call it.
    pub capability: Capability,
    /// Read-only or mutating.
    pub risk: Risk,
    /// Timeout in seconds the executor gives the tool.
    pub timeout_secs: u64,
    /// Typed argument schema.
    pub schema: ArgSchema,
    /// True when the tool touches the repository sandbox (code editor).
    pub touches_sandbox: bool,
}

impl ToolSpec {
    /// Argument schema in the small subset of JSON-Schema this registry
    /// understands: object type, `properties`, `required`, `enum`,
    /// `minLength`/`maxLength`, `minimum`/`maximum`, array length bounds.
    ///
    /// Keeping the schema as a typed value (instead of a JSON string) means a
    /// typo in a tool declaration is a compile error, not a runtime surprise in
    /// the MCP `tools/list` response.
    pub fn schema(&self) -> ArgSchema {
        self.schema
    }

    /// MCP-shaped descriptor for `tools/list`.
    pub fn to_value(&self) -> Value {
        obj! {
            "name" => self.name,
            "description" => self.description,
            "inputSchema" => obj! {
                "type" => "object",
                // A client builds its argument form from this, so every
                // declared field is advertised with its JSON type; the finer
                // rules (lengths, ranges, choices) are enforced in Rust.
                "properties" => self.properties_value(),
                "required" => Value::Array(
                    self.schema.required.iter().map(|key| Value::from(*key)).collect()
                ),
                "additionalProperties" => !self.schema.allow_extra,
            },
            "annotations" => obj! {
                "forgebrain/capability" => self.capability.as_str(),
                "forgebrain/risk" => self.risk.as_str(),
                "forgebrain/sandbox" => self.touches_sandbox,
            },
        }
    }

    /// The `properties` object of the MCP `inputSchema`.
    fn properties_value(&self) -> Value {
        let mut properties = Value::Object(Default::default());
        for field in self.schema.fields {
            let mut spec = obj! {
                "type" => field.kind.json_type(),
            };
            if let Some(choices) = field.choices {
                spec.set(
                    "enum",
                    Value::Array(choices.iter().map(|choice| Value::from(*choice)).collect()),
                );
            }
            if let Some(min) = field.min {
                // Strings and arrays are bounded by length, numbers by value.
                let key = if field.kind.is_text() {
                    "minLength"
                } else {
                    "minimum"
                };
                spec.set(key, Value::from(min));
            }
            if let Some(max) = field.max {
                let key = if field.kind.is_text() {
                    "maxLength"
                } else {
                    "maximum"
                };
                spec.set(key, Value::from(max));
            }
            if matches!(field.kind, FieldType::StringArray) {
                spec.set("items", obj! { "type" => "string" });
            }
            properties.set(field.name, spec);
        }
        properties
    }

    /// Field descriptions for the operator UI (the human-readable half of the
    /// schema above).
    pub fn describe_fields(&self) -> Value {
        let fields: Vec<Value> = self
            .schema
            .fields
            .iter()
            .map(|field| {
                obj! {
                    "name" => field.name,
                    "type" => field.kind.as_str(),
                    "required" => self.schema.required.contains(&field.name),
                    "min" => field.min,
                    "max" => field.max,
                    "choices" => match field.choices {
                        Some(choices) => Value::Array(
                            choices.iter().map(|choice| Value::from(*choice)).collect()
                        ),
                        None => Value::Null,
                    },
                }
            })
            .collect();
        Value::Array(fields)
    }
}

/// Primitive type a field accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    /// String.
    String,
    /// Integer.
    Integer,
    /// Boolean.
    Bool,
    /// Array of strings.
    StringArray,
}

impl FieldType {
    /// JSON Schema type name; `StringArray` is an `array` of `string`.
    pub const fn json_type(self) -> &'static str {
        match self {
            FieldType::String => "string",
            FieldType::Integer => "integer",
            FieldType::Bool => "boolean",
            FieldType::StringArray => "array",
        }
    }

    /// True for fields bounded by length rather than by value.
    pub const fn is_text(self) -> bool {
        matches!(self, FieldType::String | FieldType::StringArray)
    }

    /// Wire name used by the UI.
    pub const fn as_str(self) -> &'static str {
        match self {
            FieldType::String => "string",
            FieldType::Integer => "integer",
            FieldType::Bool => "boolean",
            FieldType::StringArray => "string_array",
        }
    }
}

/// One argument of a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    /// Argument name.
    pub name: &'static str,
    /// Accepted type.
    pub kind: FieldType,
    /// Lower bound (length for strings/arrays, value for integers).
    pub min: Option<i64>,
    /// Upper bound.
    pub max: Option<i64>,
    /// Allowed values, for enum-like arguments.
    pub choices: Option<&'static [&'static str]>,
}

/// Typed argument schema for one tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArgSchema {
    /// Declared arguments.
    pub fields: &'static [Field],
    /// Arguments that must be present.
    pub required: &'static [&'static str],
    /// Whether undeclared arguments are accepted (never, in this registry).
    pub allow_extra: bool,
}

/// Every tool the operator can call.
///
/// Read-only tools are diagnostics; mutating tools are the ones the owner has
/// to confirm. Names follow the MCP convention (`snake_case`, verb first).
pub const TOOLS: &[ToolSpec] = &[
    // ── PROJECT ─────────────────────────────────────────────
    ToolSpec {
        name: "inspect_project",
        description: "Список файлов и структура проекта с размерами и типами",
        capability: Capability::CodeEdit,
        risk: Risk::ReadOnly,
        timeout_secs: 10,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "path",
                    kind: FieldType::String,
                    min: None,
                    max: Some(512),
                    choices: None,
                },
                Field {
                    name: "depth",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: Some(6),
                    choices: None,
                },
            ],
            required: &[],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "read_file",
        description: "Прочитать файл проекта (только текстовые, только внутри sandbox)",
        capability: Capability::CodeEdit,
        risk: Risk::ReadOnly,
        timeout_secs: 10,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "path",
                    kind: FieldType::String,
                    min: Some(1),
                    max: Some(512),
                    choices: None,
                },
                Field {
                    name: "start_line",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: None,
                    choices: None,
                },
                Field {
                    name: "max_lines",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: Some(2000),
                    choices: None,
                },
            ],
            required: &["path"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "search_code",
        description: "Поиск по исходникам: подстрока (регулярные выражения не поддерживаются)",
        capability: Capability::CodeEdit,
        risk: Risk::ReadOnly,
        timeout_secs: 20,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "query",
                    kind: FieldType::String,
                    min: Some(2),
                    max: Some(200),
                    choices: None,
                },
                Field {
                    name: "glob",
                    kind: FieldType::String,
                    min: None,
                    max: Some(120),
                    choices: None,
                },
            ],
            required: &["query"],
            allow_extra: false,
        },
    },
    // ── CODE ────────────────────────────────────────────────
    ToolSpec {
        name: "edit_file",
        description: "Заменить фрагмент файла (готовит patch, требует подтверждения)",
        capability: Capability::CodeEdit,
        risk: Risk::Mutating,
        timeout_secs: 30,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "path",
                    kind: FieldType::String,
                    min: Some(1),
                    max: Some(512),
                    choices: None,
                },
                Field {
                    name: "old_text",
                    kind: FieldType::String,
                    min: Some(1),
                    max: Some(100_000),
                    choices: None,
                },
                Field {
                    name: "new_text",
                    kind: FieldType::String,
                    min: None,
                    max: Some(100_000),
                    choices: None,
                },
            ],
            required: &["path", "old_text", "new_text"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "create_file",
        description: "Создать файл (готовит patch, требует подтверждения)",
        capability: Capability::CodeEdit,
        risk: Risk::Mutating,
        timeout_secs: 30,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "path",
                    kind: FieldType::String,
                    min: Some(1),
                    max: Some(512),
                    choices: None,
                },
                Field {
                    name: "content",
                    kind: FieldType::String,
                    min: None,
                    max: Some(200_000),
                    choices: None,
                },
            ],
            required: &["path", "content"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "delete_file",
        description: "Удалить файл (готовит patch, требует подтверждения)",
        capability: Capability::CodeEdit,
        risk: Risk::Mutating,
        timeout_secs: 30,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[Field {
                name: "path",
                kind: FieldType::String,
                min: Some(1),
                max: Some(512),
                choices: None,
            }],
            required: &["path"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "run_tests",
        description: "Запустить cargo test в sandbox и вернуть результат",
        capability: Capability::CodeVerify,
        risk: Risk::ReadOnly,
        timeout_secs: 300,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "package",
                    kind: FieldType::String,
                    min: None,
                    max: Some(80),
                    choices: None,
                },
                Field {
                    name: "filter",
                    kind: FieldType::String,
                    min: None,
                    max: Some(120),
                    choices: None,
                },
            ],
            required: &[],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "check_build",
        description: "Собрать workspace и вернуть ошибки компиляции",
        capability: Capability::CodeVerify,
        risk: Risk::ReadOnly,
        timeout_secs: 300,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[Field {
                name: "package",
                kind: FieldType::String,
                min: None,
                max: Some(80),
                choices: None,
            }],
            required: &[],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "preview_changes",
        description: "Показать diff подготовленных изменений без применения",
        capability: Capability::CodeEdit,
        risk: Risk::ReadOnly,
        timeout_secs: 10,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[Field {
                name: "patch_id",
                kind: FieldType::String,
                min: None,
                max: Some(64),
                choices: None,
            }],
            required: &[],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "apply_patch",
        description: "Применить подготовленный patch в sandbox",
        capability: Capability::CodeEdit,
        risk: Risk::Mutating,
        timeout_secs: 60,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[Field {
                name: "patch_id",
                kind: FieldType::String,
                min: Some(1),
                max: Some(64),
                choices: None,
            }],
            required: &["patch_id"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "checkpoint_code",
        description: "Создать контрольную точку проекта для отката",
        capability: Capability::CodeCheckpoint,
        risk: Risk::Mutating,
        timeout_secs: 20,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[Field {
                name: "label",
                kind: FieldType::String,
                min: None,
                max: Some(80),
                choices: None,
            }],
            required: &[],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "rollback_room",
        description: "Откатить состояние комнаты к контрольной точке",
        capability: Capability::Rollback,
        risk: Risk::Mutating,
        timeout_secs: 20,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "room",
                    kind: FieldType::String,
                    min: Some(4),
                    max: Some(12),
                    choices: None,
                },
                Field {
                    name: "checkpoint_id",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: None,
                    choices: None,
                },
            ],
            required: &["room", "checkpoint_id"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "deploy_preview",
        description: "Собрать и отдать предпросмотр изменений",
        capability: Capability::DeployPreview,
        risk: Risk::Mutating,
        timeout_secs: 600,
        touches_sandbox: true,
        schema: ArgSchema {
            fields: &[Field {
                name: "label",
                kind: FieldType::String,
                min: None,
                max: Some(80),
                choices: None,
            }],
            required: &[],
            allow_extra: false,
        },
    },
    // ── GAME ────────────────────────────────────────────────
    ToolSpec {
        name: "inspect_room",
        description: "Детали комнаты: игроки, вопрос, таймер, состояние",
        capability: Capability::RoomsRead,
        risk: Risk::ReadOnly,
        timeout_secs: 10,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[Field {
                name: "room",
                kind: FieldType::String,
                min: Some(4),
                max: Some(12),
                choices: None,
            }],
            required: &["room"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "join_room",
        description: "Войти в комнату (наблюдение или участие)",
        capability: Capability::RoomEnterAny,
        risk: Risk::Mutating,
        timeout_secs: 10,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "room",
                    kind: FieldType::String,
                    min: Some(4),
                    max: Some(12),
                    choices: None,
                },
                Field {
                    name: "ghost",
                    kind: FieldType::Bool,
                    min: None,
                    max: None,
                    choices: None,
                },
            ],
            required: &["room"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "modify_room",
        description: "Изменить состояние комнаты: пауза, продолжение, кик, смена хоста",
        capability: Capability::RoomsControl,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "room",
                    kind: FieldType::String,
                    min: Some(4),
                    max: Some(12),
                    choices: None,
                },
                Field {
                    name: "action",
                    kind: FieldType::String,
                    min: None,
                    max: None,
                    choices: Some(&["pause", "resume", "kick", "host", "close", "restart"]),
                },
                Field {
                    name: "target",
                    kind: FieldType::String,
                    min: None,
                    max: Some(120),
                    choices: None,
                },
            ],
            required: &["room", "action"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "modify_question",
        description: "Заменить вопрос, варианты или верный ответ",
        capability: Capability::RealityRewrite,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "room",
                    kind: FieldType::String,
                    min: Some(4),
                    max: Some(12),
                    choices: None,
                },
                Field {
                    name: "question",
                    kind: FieldType::String,
                    min: Some(3),
                    max: Some(200),
                    choices: None,
                },
                Field {
                    name: "options",
                    kind: FieldType::StringArray,
                    min: Some(2),
                    max: Some(6),
                    choices: None,
                },
                Field {
                    name: "correct_index",
                    kind: FieldType::Integer,
                    min: Some(0),
                    max: Some(5),
                    choices: None,
                },
            ],
            required: &["room", "question", "options", "correct_index"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "modify_game_state",
        description: "Изменить очки, таймер, жизни или серию игрока",
        capability: Capability::GameControl,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "room",
                    kind: FieldType::String,
                    min: Some(4),
                    max: Some(12),
                    choices: None,
                },
                Field {
                    name: "player",
                    kind: FieldType::String,
                    min: Some(1),
                    max: Some(120),
                    choices: None,
                },
                Field {
                    name: "field",
                    kind: FieldType::String,
                    min: None,
                    max: None,
                    choices: Some(&["score", "lives", "streak", "timer"]),
                },
                Field {
                    name: "value",
                    kind: FieldType::Integer,
                    min: Some(-1_000_000),
                    max: Some(1_000_000),
                    choices: None,
                },
            ],
            required: &["room", "player", "field", "value"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "apply_power",
        description: "Применить одну из 24 способностей к комнате или игроку",
        capability: Capability::PowerAdmin,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "room",
                    kind: FieldType::String,
                    min: Some(4),
                    max: Some(12),
                    choices: None,
                },
                Field {
                    name: "power",
                    kind: FieldType::String,
                    min: None,
                    max: None,
                    choices: Some(&[
                        "peek",
                        "freeze",
                        "steal",
                        "double",
                        "hijack",
                        "rewrite",
                        "mute",
                        "jinx",
                        "leech",
                        "blind",
                        "swap",
                        "hint",
                        "chaos",
                        "shield",
                        "rewind",
                        "magnet",
                        "portal",
                        "overclock",
                        "phantom",
                        "curse",
                        "crown",
                        "reroll",
                        "decoy",
                        "nova",
                    ]),
                },
                Field {
                    name: "target",
                    kind: FieldType::String,
                    min: None,
                    max: Some(120),
                    choices: None,
                },
            ],
            required: &["room", "power"],
            allow_extra: false,
        },
    },
    // ── USER ────────────────────────────────────────────────
    ToolSpec {
        name: "manage_user",
        description: "Предупреждение, мут, бан или разбан аккаунта",
        capability: Capability::UsersModerate,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "user_id",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: None,
                    choices: None,
                },
                Field {
                    name: "action",
                    kind: FieldType::String,
                    min: None,
                    max: None,
                    choices: Some(&["warn", "mute", "ban", "unban"]),
                },
                Field {
                    name: "reason",
                    kind: FieldType::String,
                    min: None,
                    max: Some(200),
                    choices: None,
                },
                Field {
                    name: "minutes",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: Some(525_600),
                    choices: None,
                },
            ],
            required: &["user_id", "action"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "manage_role",
        description: "Выдать или отозвать скрытую роль (только Owner)",
        capability: Capability::RolesManage,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "user_id",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: None,
                    choices: None,
                },
                Field {
                    name: "role",
                    kind: FieldType::String,
                    min: None,
                    max: None,
                    choices: Some(&["player", "cheater", "admin", "owner"]),
                },
                Field {
                    name: "reason",
                    kind: FieldType::String,
                    min: None,
                    max: Some(200),
                    choices: None,
                },
            ],
            required: &["user_id", "role"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "manage_session",
        description: "Отозвать сессию или выполнить принудительный logout",
        capability: Capability::SessionsManage,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "user_id",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: None,
                    choices: None,
                },
                Field {
                    name: "session_id",
                    kind: FieldType::String,
                    min: None,
                    max: Some(128),
                    choices: None,
                },
            ],
            required: &["user_id"],
            allow_extra: false,
        },
    },
    // ── SYSTEM ──────────────────────────────────────────────
    ToolSpec {
        name: "inspect_logs",
        description: "Последние записи журнала (фильтры по уровню)",
        capability: Capability::SystemRead,
        risk: Risk::ReadOnly,
        timeout_secs: 10,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "limit",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: Some(500),
                    choices: None,
                },
                Field {
                    name: "level",
                    kind: FieldType::String,
                    min: None,
                    max: None,
                    choices: Some(&["error", "warn", "info"]),
                },
            ],
            required: &[],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "system_status",
        description: "Состояние backend, базы, WebSocket и AI",
        capability: Capability::SystemRead,
        risk: Risk::ReadOnly,
        timeout_secs: 10,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[],
            required: &[],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "manage_config",
        description: "Изменить конфигурацию платформы (ограниченный набор ключей)",
        capability: Capability::SystemConfigure,
        risk: Risk::Mutating,
        timeout_secs: 15,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "key",
                    kind: FieldType::String,
                    min: Some(1),
                    max: Some(60),
                    choices: None,
                },
                Field {
                    name: "value",
                    kind: FieldType::String,
                    min: None,
                    max: Some(200),
                    choices: None,
                },
            ],
            required: &["key", "value"],
            allow_extra: false,
        },
    },
    ToolSpec {
        name: "audit_trail",
        description: "История действий: actor, action, target, результат",
        capability: Capability::AuditRead,
        risk: Risk::ReadOnly,
        timeout_secs: 10,
        touches_sandbox: false,
        schema: ArgSchema {
            fields: &[
                Field {
                    name: "limit",
                    kind: FieldType::Integer,
                    min: Some(1),
                    max: Some(500),
                    choices: None,
                },
                Field {
                    name: "actor",
                    kind: FieldType::String,
                    min: None,
                    max: Some(80),
                    choices: None,
                },
                Field {
                    name: "action",
                    kind: FieldType::String,
                    min: None,
                    max: Some(80),
                    choices: None,
                },
            ],
            required: &[],
            allow_extra: false,
        },
    },
];

/// Why a tool call was refused before approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    /// No tool with that name. Deliberately does not echo the name back.
    Unknown,
    /// The caller lacks the capability.
    Forbidden {
        /// Capability the tool needs.
        capability: Capability,
    },
    /// Arguments failed validation.
    InvalidArguments(String),
    /// A required approval is missing, expired or already used.
    ApprovalRequired,
    /// The approval was issued for different arguments.
    ApprovalMismatch,
    /// The executor failed.
    Execution(String),
}

impl ToolError {
    /// Stable client error code.
    pub const fn code(&self) -> &'static str {
        match self {
            ToolError::Unknown => "tool_unknown",
            ToolError::Forbidden { .. } => "tool_forbidden",
            ToolError::InvalidArguments(_) => "tool_bad_arguments",
            ToolError::ApprovalRequired => "tool_approval_required",
            ToolError::ApprovalMismatch => "tool_approval_mismatch",
            ToolError::Execution(_) => "tool_execution_failed",
        }
    }

    /// Human message.
    pub fn message(&self) -> String {
        match self {
            ToolError::Unknown => "Инструмент не найден".to_string(),
            ToolError::Forbidden { .. } => "Недостаточно прав для инструмента".to_string(),
            ToolError::InvalidArguments(detail) => format!("Некорректные аргументы: {detail}"),
            ToolError::ApprovalRequired => "Требуется подтверждение владельца".to_string(),
            ToolError::ApprovalMismatch => {
                "Подтверждение относится к другим аргументам".to_string()
            }
            ToolError::Execution(detail) => format!("Ошибка выполнения: {detail}"),
        }
    }
}

/// Registry of declared tools with validation, permission checks and digests.
#[derive(Debug, Default, Clone)]
pub struct ToolRegistry {
    by_name: BTreeMap<&'static str, &'static ToolSpec>,
}

impl ToolRegistry {
    /// Build from the static table.
    pub fn new() -> Self {
        let by_name = TOOLS.iter().map(|spec| (spec.name, spec)).collect();
        Self { by_name }
    }

    /// Look a tool up by name.
    pub fn lookup(&self, name: &str) -> Option<&'static ToolSpec> {
        self.by_name.get(name).copied()
    }

    /// Every tool, in declaration order.
    pub fn all(&self) -> &'static [ToolSpec] {
        TOOLS
    }

    /// Tools the principal may call — used to build the model's tool list so a
    /// lower tier never sees a tool it could not use.
    pub fn visible_to(&self, principal: &Principal) -> Vec<&'static ToolSpec> {
        TOOLS
            .iter()
            .filter(|spec| principal.can(spec.capability))
            .collect()
    }

    /// Validate arguments against the tool's typed schema.
    ///
    /// This rejects exactly the mistakes a model makes — missing required key,
    /// wrong type, unknown key, out-of-range value, bad enum choice — and is a
    /// faithful mirror of what `tools/list` advertises.
    pub fn validate(&self, spec: &ToolSpec, arguments: &Value) -> Result<(), ToolError> {
        let Some(object) = arguments.as_object() else {
            return Err(ToolError::InvalidArguments(
                "аргументы должны быть объектом".into(),
            ));
        };
        let schema = spec.schema;

        for key in schema.required {
            if !object.contains_key(*key) {
                return Err(ToolError::InvalidArguments(format!("нет поля {key}")));
            }
        }
        for (key, value) in object {
            let Some(field) = schema.fields.iter().find(|field| field.name == key) else {
                if schema.allow_extra {
                    continue;
                }
                return Err(ToolError::InvalidArguments(format!("лишнее поле {key}")));
            };
            check_field(field, value)?;
        }
        // Path arguments in the sandbox must not escape it.
        if spec.touches_sandbox {
            for key in ["path", "glob"] {
                if let Some(path) = object.get(key).and_then(Value::as_str) {
                    if !is_safe_relative_path(path) {
                        return Err(ToolError::InvalidArguments(format!(
                            "путь {key} выходит за пределы sandbox"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// Full gate: lookup, permission, validation. Returns the spec and the
    /// canonical argument digest used for approvals.
    pub fn prepare(
        &self,
        principal: &Principal,
        name: &str,
        arguments: &Value,
    ) -> Result<PreparedCall, ToolError> {
        let spec = self.lookup(name).ok_or(ToolError::Unknown)?;
        // Authorise before validating: an unauthorised caller must not be able
        // to probe a tool's argument surface through error messages.
        principal
            .require(spec.capability)
            .map_err(|_| ToolError::Forbidden {
                capability: spec.capability,
            })?;
        self.validate(spec, arguments)?;
        Ok(PreparedCall {
            spec,
            arguments: arguments.clone(),
            digest: digest_arguments(spec.name, arguments),
        })
    }
}

/// A tool call that passed every static check, ready to execute or to be
/// turned into an approval request.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedCall {
    /// The tool.
    pub spec: &'static ToolSpec,
    /// Validated arguments.
    pub arguments: Value,
    /// Canonical digest binding an approval to these arguments.
    pub digest: String,
}

/// Reject paths that could escape the sandbox or reach credentials.
///
/// The operator never gets a shell and never reads outside the repository
/// sandbox; this is the first of the two checks (the second is in the sandbox
/// file service, which resolves the path and compares canonical forms).
pub fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty() || path.len() > 512 {
        return false;
    }
    if path.starts_with('/') || path.contains('\\') || path.contains('\0') {
        return false;
    }
    let lowered = path.to_ascii_lowercase();
    // Secret material and VCS internals are never exposed to the operator.
    const DENIED: [&str; 8] = [
        ".git/",
        ".env",
        "secret",
        "credential",
        ".netrc",
        "id_rsa",
        "token",
        "password",
    ];
    if DENIED.iter().any(|needle| lowered.contains(needle)) {
        return false;
    }
    path.split('/')
        .all(|segment| !matches!(segment, ".." | ".") && !segment.is_empty())
}

/// Validate one field against its declaration.
fn check_field(field: &Field, value: &Value) -> Result<(), ToolError> {
    let bad = |what: &str| {
        Err(ToolError::InvalidArguments(format!(
            "поле {}: {what}",
            field.name
        )))
    };
    match field.kind {
        FieldType::String => {
            let Some(text) = value.as_str() else {
                return bad("ожидалась строка");
            };
            let len = text.chars().count() as i64;
            if let Some(min) = field.min {
                if len < min {
                    return bad("слишком короткое");
                }
            }
            if let Some(max) = field.max {
                if len > max {
                    return bad("слишком длинное");
                }
            }
            if let Some(choices) = field.choices {
                if !choices.contains(&text) {
                    return bad("недопустимое значение");
                }
            }
            Ok(())
        }
        FieldType::Integer => {
            let Some(number) = value.as_i64() else {
                return bad("ожидалось целое число");
            };
            if let Some(min) = field.min {
                if number < min {
                    return bad("меньше минимума");
                }
            }
            if let Some(max) = field.max {
                if number > max {
                    return bad("больше максимума");
                }
            }
            Ok(())
        }
        FieldType::Bool => match value.as_bool() {
            Some(_) => Ok(()),
            None => bad("ожидалось true/false"),
        },
        FieldType::StringArray => {
            let Some(items) = value.as_array() else {
                return bad("ожидался массив строк");
            };
            let len = items.len() as i64;
            if let Some(min) = field.min {
                if len < min {
                    return bad("слишком мало элементов");
                }
            }
            if let Some(max) = field.max {
                if len > max {
                    return bad("слишком много элементов");
                }
            }
            for item in items {
                if item.as_str().is_none() {
                    return bad("элемент не строка");
                }
            }
            Ok(())
        }
    }
}

/// Canonical digest of a call: tool name plus arguments with sorted keys.
///
/// Approvals are bound to this string. Re-serialising with sorted keys means
/// `{"a":1,"b":2}` and `{"b":2,"a":1}` produce the same digest (they are the
/// same call), while any change of value produces a different one.
pub fn digest_arguments(tool: &str, arguments: &Value) -> String {
    let canonical = canonical_json(arguments);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a offset basis
    for byte in tool.as_bytes().iter().chain(canonical.as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{tool}:{hash:016x}:{:x}", canonical.len())
}

/// Serialise with object keys sorted, so the digest is stable.
///
/// [`Value`] keeps objects in a `BTreeMap`, so its own serialiser is already
/// canonical; this wrapper documents the requirement at the call site.
fn canonical_json(value: &Value) -> String {
    value.canonical()
}

/// State of an approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalStatus {
    /// Waiting for the owner.
    Pending,
    /// Owner confirmed; the action may run exactly once.
    Approved,
    /// Owner refused.
    Rejected,
    /// The action ran.
    Executed,
    /// TTL elapsed before the owner acted.
    Expired,
}

impl ApprovalStatus {
    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            ApprovalStatus::Pending => "pending",
            ApprovalStatus::Approved => "approved",
            ApprovalStatus::Rejected => "rejected",
            ApprovalStatus::Executed => "executed",
            ApprovalStatus::Expired => "expired",
        }
    }
}

/// A mutating action awaiting the owner's confirmation.
///
/// The approval is bound to `tool` + `digest` + `arguments`, so what the owner
/// saw is exactly what runs. `consumed` makes it single-use.
#[derive(Debug, Clone, PartialEq)]
pub struct Approval {
    /// Unique id (`apr_<n>`), stable across the UI and the audit log.
    pub id: String,
    /// Tool name.
    pub tool: String,
    /// Digest of the approved arguments.
    pub digest: String,
    /// The exact arguments, shown in the diff/preview panel.
    pub arguments: Value,
    /// Who requested it.
    pub requested_by: i64,
    /// Human summary for the approval card.
    pub summary: String,
    /// Current state.
    pub status: ApprovalStatus,
    /// Deadline (unix seconds). After this the approval is expired.
    pub expires_at: i64,
    /// Set once executed, so a replay is refused.
    pub consumed: bool,
}

impl Approval {
    /// Can this approval authorise `digest` right now?
    pub fn authorises(&self, digest: &str, now: i64) -> bool {
        self.status == ApprovalStatus::Approved
            && !self.consumed
            && self.digest == digest
            && now <= self.expires_at
    }
}

/// In-memory approval store.
///
/// Production persists the same rows (`ai_approvals` table) so an approval
/// survives a restart; this type is the pure decision logic shared by both.
#[derive(Debug, Default)]
pub struct ApprovalStore {
    approvals: HashMap<String, Approval>,
    next_id: u64,
}

impl ApprovalStore {
    /// Empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a mutating call and return the approval card to show.
    pub fn request(
        &mut self,
        call: &PreparedCall,
        requested_by: i64,
        now: i64,
        ttl_secs: i64,
    ) -> Approval {
        self.next_id += 1;
        let approval = Approval {
            id: format!("apr_{}", self.next_id),
            tool: call.spec.name.to_string(),
            digest: call.digest.clone(),
            arguments: call.arguments.clone(),
            requested_by,
            summary: summarise(call),
            status: ApprovalStatus::Pending,
            expires_at: now.saturating_add(ttl_secs),
            consumed: false,
        };
        self.approvals.insert(approval.id.clone(), approval.clone());
        approval
    }

    /// Owner decision.
    pub fn decide(&mut self, id: &str, approve: bool, now: i64) -> Result<&Approval, ToolError> {
        let approval = self
            .approvals
            .get_mut(id)
            .ok_or(ToolError::ApprovalRequired)?;
        if now > approval.expires_at {
            approval.status = ApprovalStatus::Expired;
            return Err(ToolError::ApprovalRequired);
        }
        if approval.status != ApprovalStatus::Pending {
            return Err(ToolError::ApprovalRequired);
        }
        approval.status = if approve {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        };
        Ok(approval)
    }

    /// Consume an approval for exactly one execution.
    pub fn consume(&mut self, id: &str, digest: &str, now: i64) -> Result<(), ToolError> {
        let approval = self
            .approvals
            .get_mut(id)
            .ok_or(ToolError::ApprovalRequired)?;
        if now > approval.expires_at && approval.status != ApprovalStatus::Executed {
            approval.status = ApprovalStatus::Expired;
            return Err(ToolError::ApprovalRequired);
        }
        if !approval.authorises(digest, now) {
            return Err(
                if approval.status == ApprovalStatus::Approved && approval.digest != digest {
                    ToolError::ApprovalMismatch
                } else {
                    ToolError::ApprovalRequired
                },
            );
        }
        approval.consumed = true;
        approval.status = ApprovalStatus::Executed;
        Ok(())
    }

    /// Fetch one approval.
    pub fn get(&self, id: &str) -> Option<&Approval> {
        self.approvals.get(id)
    }

    /// Pending approvals, newest first.
    pub fn pending(&self) -> Vec<&Approval> {
        let mut list: Vec<&Approval> = self
            .approvals
            .values()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
            .collect();
        list.sort_by(|a, b| b.id.cmp(&a.id));
        list
    }

    /// Re-insert a persisted approval after a restart.
    ///
    /// States are preserved verbatim, so an approval that was already consumed
    /// or rejected stays that way: recovery can never widen authority.
    pub fn restore(&mut self, approval: Approval) {
        if let Some(rest) = approval.id.strip_prefix("apr_") {
            if let Ok(number) = rest.parse::<u64>() {
                self.next_id = self.next_id.max(number);
            }
        }
        self.approvals.insert(approval.id.clone(), approval);
    }

    /// Every approval, oldest first (for persistence).
    pub fn all(&self) -> Vec<&Approval> {
        let mut list: Vec<&Approval> = self.approvals.values().collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    /// Total approvals ever created, for the dashboard counter.
    pub fn count(&self) -> usize {
        self.approvals.len()
    }
}

/// Human summary of a call for the approval card.
fn summarise(call: &PreparedCall) -> String {
    let args = &call.arguments;
    match call.spec.name {
        "edit_file" | "create_file" | "delete_file" => format!(
            "{} → {}",
            call.spec.name,
            args.get("path").as_str().unwrap_or("?")
        ),
        "manage_role" => format!(
            "Роль {} → {}",
            args.get("role").as_str().unwrap_or("?"),
            args.get("user_id").as_i64().unwrap_or(0)
        ),
        "modify_room" | "modify_question" | "modify_game_state" | "apply_power" => format!(
            "{}: {}",
            args.get("room").as_str().unwrap_or("?"),
            call.spec.name
        ),
        other => other.to_string(),
    }
}

/// How a tool call resolved.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Read-only: run now.
    Execute,
    /// Mutating: show this card and wait.
    AwaitApproval(Box<Approval>),
}

/// Plan step shown in the operator's plan panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    /// One-based order.
    pub index: usize,
    /// What the operator intends to do.
    pub description: String,
    /// Tool it will use, when known.
    pub tool: Option<String>,
    /// Read-only or mutating.
    pub risk: Risk,
}

/// A plan the operator presented before acting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Session id the plan belongs to.
    pub session_id: String,
    /// Free-form goal extracted from the owner's request.
    pub goal: String,
    /// Ordered steps.
    pub steps: Vec<PlanStep>,
    /// True when at least one step mutates state.
    pub needs_approval: bool,
}

impl Plan {
    /// Build a plan from already-classified steps.
    pub fn new(
        session_id: impl Into<String>,
        goal: impl Into<String>,
        steps: Vec<PlanStep>,
    ) -> Self {
        let needs_approval = steps.iter().any(|step| step.risk == Risk::Mutating);
        Self {
            session_id: session_id.into(),
            goal: goal.into(),
            steps,
            needs_approval,
        }
    }
}

/// Registry + approvals, i.e. the operator's whole decision surface.
#[derive(Debug, Default)]
pub struct Operator {
    /// Tool registry.
    pub registry: ToolRegistry,
    /// Approval queue.
    pub approvals: ApprovalStore,
}

impl Operator {
    /// Fresh operator with the full registry.
    pub fn new() -> Self {
        Self {
            registry: ToolRegistry::new(),
            approvals: ApprovalStore::new(),
        }
    }

    /// Classify a call. Read-only runs now, mutating becomes an approval.
    pub fn classify(
        &mut self,
        principal: &Principal,
        name: &str,
        arguments: &Value,
        now: i64,
    ) -> Result<Decision, ToolError> {
        let call = self.registry.prepare(principal, name, arguments)?;
        match call.spec.risk {
            Risk::ReadOnly => Ok(Decision::Execute),
            Risk::Mutating => {
                // A mutating call never executes here. It becomes an approval
                // card; deciding it is a *separate* capability (see
                // [`Operator::decide`]) held by the Owner alone.
                let approval =
                    self.approvals
                        .request(&call, principal.user_id.unwrap_or_default(), now, 900);
                Ok(Decision::AwaitApproval(Box::new(approval)))
            }
        }
    }

    /// Owner decision on a pending approval.
    ///
    /// This is the only place a mutating action becomes runnable. An Admin
    /// holds `CodeEdit`/`RoomsControl` and can therefore *propose*, but only a
    /// principal with [`Capability::ApproveMutations`] can confirm — so an
    /// administrator cannot push through their own change.
    pub fn decide(
        &mut self,
        principal: &Principal,
        approval_id: &str,
        approve: bool,
        now: i64,
    ) -> Result<Approval, ToolError> {
        principal
            .require(Capability::ApproveMutations)
            .map_err(|_| ToolError::Forbidden {
                capability: Capability::ApproveMutations,
            })?;
        let decided = self.approvals.decide(approval_id, approve, now)?.clone();
        Ok(decided)
    }

    /// Execute a mutating call against a previously granted approval.
    pub fn execute_approved(
        &mut self,
        principal: &Principal,
        approval_id: &str,
        name: &str,
        arguments: &Value,
        now: i64,
    ) -> Result<PreparedCall, ToolError> {
        let call = self.registry.prepare(principal, name, arguments)?;
        self.approvals.consume(approval_id, &call.digest, now)?;
        Ok(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgebrain_permissions::Tier;

    #[test]
    fn every_tool_advertises_a_usable_input_schema() {
        for spec in TOOLS {
            let descriptor = spec.to_value();
            let schema = descriptor.get("inputSchema");
            assert_eq!(schema.get("type").as_str(), Some("object"), "{}", spec.name);
            let properties = schema.get("properties");
            assert!(
                properties.is_object(),
                "{} has no properties object",
                spec.name
            );
            // Every declared field must appear with a JSON Schema type that a
            // client can build a form from, and every required field must be
            // among them.
            for field in spec.schema.fields {
                let property = properties.get(field.name);
                let kind = property.get("type").as_str().unwrap_or_default();
                assert!(
                    matches!(kind, "string" | "integer" | "boolean" | "array"),
                    "{}:{} has wire type {kind:?}",
                    spec.name,
                    field.name
                );
                assert!(
                    !spec.schema.required.contains(&field.name) || property.is_object(),
                    "{}: required field {} is not advertised",
                    spec.name,
                    field.name
                );
                let bounds = ["minLength", "maxLength", "minimum", "maximum"];
                for key in bounds {
                    if !property.get(key).is_null() {
                        assert!(
                            property.get(key).as_i64().is_some(),
                            "{}:{} has a non-numeric {key}",
                            spec.name,
                            field.name
                        );
                    }
                }
                if kind == "array" {
                    assert_eq!(
                        property.get("items").get("type").as_str(),
                        Some("string"),
                        "{}:{} array items are not strings",
                        spec.name,
                        field.name
                    );
                }
            }
            for required in spec.schema.required {
                assert!(
                    spec.schema
                        .fields
                        .iter()
                        .any(|field| field.name == *required),
                    "{}: required {required} is not a declared field",
                    spec.name
                );
            }
        }
    }

    /// Test helper: parse a JSON literal into the shared value type.
    fn json(text: &str) -> Value {
        Value::parse(text).expect("test fixture is valid JSON")
    }

    fn owner() -> Principal {
        Principal::account(1, Tier::Owner)
    }

    fn admin() -> Principal {
        Principal::account(2, Tier::Admin)
    }

    #[test]
    fn registry_names_are_unique_and_validated() {
        let registry = ToolRegistry::new();
        for spec in registry.all() {
            assert!(
                registry.lookup(spec.name).is_some(),
                "{} missing",
                spec.name
            );
            // Every tool must advertise a schema the operator UI can render,
            // and every required key must be a declared field.
            for key in spec.schema.required {
                assert!(
                    spec.schema.fields.iter().any(|field| field.name == *key),
                    "{}: required {key} is not declared",
                    spec.name
                );
            }
            assert!(spec.timeout_secs > 0, "{}: no timeout", spec.name);
        }
        let mut names: Vec<&str> = registry.all().iter().map(|spec| spec.name).collect();
        names.sort_unstable();
        let total = names.len();
        names.dedup();
        assert_eq!(names.len(), total);
    }

    #[test]
    fn every_mutating_tool_stops_at_the_approval_gate() {
        let registry = ToolRegistry::new();
        let mut operator = Operator::new();
        // Minimum valid arguments for the tools under test: the point of the
        // test is the approval gate, so the arguments must pass validation.
        let examples = [
            (
                "edit_file",
                r#"{"path": "README.md", "old_text": "a", "new_text": "b"}"#,
            ),
            ("create_file", r#"{"path": "docs/x.md", "content": "hi"}"#),
            ("delete_file", r#"{"path": "docs/x.md"}"#),
            ("apply_patch", r#"{"patch_id": "patch_1"}"#),
            ("checkpoint_code", r#"{"label": "before"}"#),
            ("rollback_room", r#"{"room": "ABC123", "checkpoint_id": 1}"#),
            ("deploy_preview", r#"{"label": "preview"}"#),
            ("join_room", r#"{"room": "ABC123", "ghost": true}"#),
            ("modify_room", r#"{"room": "ABC123", "action": "pause"}"#),
            (
                "modify_question",
                r#"{"room": "ABC123", "question": "Столица Франции?", "options": ["Париж", "Лион"], "correct_index": 0}"#,
            ),
            (
                "modify_game_state",
                r#"{"room": "ABC123", "player": "Аня", "field": "score", "value": 10}"#,
            ),
            ("apply_power", r#"{"room": "ABC123", "power": "peek"}"#),
            ("manage_user", r#"{"user_id": 5, "action": "warn"}"#),
            ("manage_role", r#"{"user_id": 5, "role": "cheater"}"#),
            ("manage_session", r#"{"user_id": 5}"#),
            ("manage_config", r#"{"key": "rooms.max", "value": "100"}"#),
            ("audit_trail", r#"{"limit": 10}"#),
        ];
        for spec in registry.all().iter().filter(|s| s.risk == Risk::Mutating) {
            let principal = Principal::account(1, spec.capability.minimum_tier());
            let example = examples
                .iter()
                .find(|(name, _)| *name == spec.name)
                .map(|(_, args)| json(args))
                .unwrap_or_else(|| json(r#"{}"#));
            // Even at the tool's own tier a mutating call only ever produces
            // an approval card — never an execution.
            let attempt = operator.classify(&principal, spec.name, &example, 0);
            assert!(
                matches!(attempt, Ok(Decision::AwaitApproval(_))),
                "{} must stop at the approval gate, got {attempt:?}",
                spec.name
            );
            // And the actor still cannot confirm their own request unless they
            // are an Owner.
            if let Ok(Decision::AwaitApproval(approval)) = attempt {
                let decision = operator.decide(&principal, &approval.id, true, 1);
                if principal.can(Capability::ApproveMutations) {
                    assert!(decision.is_ok(), "{}: owner may approve", spec.name);
                } else {
                    assert_eq!(
                        decision,
                        Err(ToolError::Forbidden {
                            capability: Capability::ApproveMutations
                        }),
                        "{}: non-owner must not approve",
                        spec.name
                    );
                }
            }
        }
    }

    #[test]
    fn read_only_tools_execute_for_the_tiers_that_hold_them() {
        let mut operator = Operator::new();
        assert_eq!(
            operator.classify(&owner(), "system_status", &json(r#"{}"#), 0),
            Ok(Decision::Execute)
        );
        // An admin holds SystemRead.
        assert_eq!(
            operator.classify(&admin(), "system_status", &json(r#"{}"#), 0),
            Ok(Decision::Execute)
        );
        // A player does not.
        let player = Principal::account(3, Tier::Player);
        assert!(matches!(
            operator.classify(&player, "system_status", &json(r#"{}"#), 0),
            Err(ToolError::Forbidden { .. })
        ));
    }

    #[test]
    fn approvals_are_bound_to_the_exact_arguments() {
        let mut operator = Operator::new();
        let original = json(r#"{"label": "before refactor"}"#);
        let decision = operator
            .classify(&owner(), "checkpoint_code", &original, 100)
            .expect("classify");
        let Decision::AwaitApproval(approval) = decision else {
            panic!("checkpoint must be mutating");
        };
        operator
            .decide(&owner(), &approval.id, true, 110)
            .expect("approve");

        // A different argument set cannot reuse the approval.
        let tampered = json(r#"{"label": "after refactor"}"#);
        assert_eq!(
            operator.execute_approved(&owner(), &approval.id, "checkpoint_code", &tampered, 120),
            Err(ToolError::ApprovalMismatch)
        );
        // The original arguments still work, exactly once.
        assert!(operator
            .execute_approved(&owner(), &approval.id, "checkpoint_code", &original, 120)
            .is_ok());
        assert_eq!(
            operator.execute_approved(&owner(), &approval.id, "checkpoint_code", &original, 121),
            Err(ToolError::ApprovalRequired)
        );
    }

    #[test]
    fn a_rejected_approval_never_executes() {
        let mut operator = Operator::new();
        let args = json(r#"{"path": "a.txt", "content": "x"}"#);
        let Decision::AwaitApproval(approval) = operator
            .classify(&owner(), "create_file", &args, 0)
            .expect("classify")
        else {
            panic!("create_file must be mutating");
        };
        operator
            .decide(&owner(), &approval.id, false, 1)
            .expect("reject");
        assert_eq!(
            operator.execute_approved(&owner(), &approval.id, "create_file", &args, 2),
            Err(ToolError::ApprovalRequired)
        );
    }

    #[test]
    fn an_expired_approval_never_executes() {
        let mut operator = Operator::new();
        let args = json(r#"{"user_id": 5, "role": "owner"}"#);
        let Decision::AwaitApproval(approval) = operator
            .classify(&owner(), "manage_role", &args, 0)
            .expect("classify")
        else {
            panic!("manage_role must be mutating");
        };
        operator
            .decide(&owner(), &approval.id, true, 10)
            .expect("approve");
        assert_eq!(
            operator.execute_approved(&owner(), &approval.id, "manage_role", &args, 10_000),
            Err(ToolError::ApprovalRequired)
        );
    }

    #[test]
    fn schema_validation_rejects_bad_shapes() {
        let registry = ToolRegistry::new();
        let owner = owner();
        // Missing required key.
        assert!(matches!(
            registry.prepare(&owner, "read_file", &json(r#"{}"#)),
            Err(ToolError::InvalidArguments(_))
        ));
        // Wrong type.
        assert!(matches!(
            registry.prepare(&owner, "read_file", &json(r#"{"path": 5}"#)),
            Err(ToolError::InvalidArguments(_))
        ));
        // Unknown property.
        assert!(matches!(
            registry.prepare(
                &owner,
                "manage_role",
                &json(r#"{"user_id": 1, "role": "owner", "sudo": true}"#)
            ),
            Err(ToolError::InvalidArguments(_))
        ));
        // Enum violation.
        assert!(matches!(
            registry.prepare(
                &owner,
                "manage_role",
                &json(r#"{"user_id": 1, "role": "root"}"#)
            ),
            Err(ToolError::InvalidArguments(_))
        ));
    }

    #[test]
    fn sandbox_paths_cannot_escape() {
        let registry = ToolRegistry::new();
        for path in [
            "/etc/passwd",
            "../Cargo.toml",
            "crates/../../etc/passwd",
            ".git/config",
            ".env",
            "crates/secret/keys.txt",
            "a\\b",
        ] {
            let args = obj! { "path" => path };
            assert!(
                matches!(
                    registry.prepare(&owner(), "read_file", &args),
                    Err(ToolError::InvalidArguments(_))
                ),
                "{path} should be refused"
            );
        }
        for path in [
            "Cargo.toml",
            "crates/server/src/main.rs",
            "frontend/public/app.js",
            "apps/web-client/public/icons/powers/nova.svg",
        ] {
            let args = obj! { "path" => path };
            assert!(
                registry.prepare(&owner(), "read_file", &args).is_ok(),
                "{path} should be allowed"
            );
        }
    }

    #[test]
    fn visible_tools_follow_the_tier() {
        let registry = ToolRegistry::new();
        let owner_tools = registry.visible_to(&owner()).len();
        let admin_tools = registry.visible_to(&admin()).len();
        let player_tools = registry
            .visible_to(&Principal::account(9, Tier::Player))
            .len();
        assert!(owner_tools > admin_tools);
        assert!(admin_tools > player_tools);
        assert_eq!(player_tools, 0, "a player holds no operator tool at all");
    }

    #[test]
    fn unknown_tools_are_not_echoed_back() {
        let registry = ToolRegistry::new();
        assert_eq!(registry.lookup("rm_rf"), None);
        assert_eq!(
            registry.prepare(&owner(), "rm_rf", &json(r#"{}"#)),
            Err(ToolError::Unknown)
        );
        assert_eq!(ToolError::Unknown.message(), "Инструмент не найден");
    }

    #[test]
    fn digest_is_order_insensitive_and_value_sensitive() {
        let a = json(r#"{"a": 1, "b": [1, 2]}"#);
        let b = json(r#"{"b": [1, 2], "a": 1}"#);
        let c = json(r#"{"a": 2, "b": [1, 2]}"#);
        assert_eq!(digest_arguments("t", &a), digest_arguments("t", &b));
        assert_ne!(digest_arguments("t", &a), digest_arguments("t", &c));
        assert_ne!(digest_arguments("t", &a), digest_arguments("u", &a));
    }

    #[test]
    fn plans_flag_when_they_need_approval() {
        let read_only = Plan::new(
            "s1",
            "посмотреть статус",
            vec![PlanStep {
                index: 1,
                description: "прочитать статус".into(),
                tool: Some("system_status".into()),
                risk: Risk::ReadOnly,
            }],
        );
        assert!(!read_only.needs_approval);

        let mutating = Plan::new(
            "s1",
            "выдать роль",
            vec![PlanStep {
                index: 1,
                description: "выдать admin".into(),
                tool: Some("manage_role".into()),
                risk: Risk::Mutating,
            }],
        );
        assert!(mutating.needs_approval);
    }

    #[test]
    fn pending_list_shrinks_after_a_decision() {
        let mut operator = Operator::new();
        let args = json(r#"{"path": "docs/new.md", "content": "hi"}"#);
        let Decision::AwaitApproval(approval) = operator
            .classify(&owner(), "create_file", &args, 0)
            .unwrap()
        else {
            panic!("mutating");
        };
        assert_eq!(operator.approvals.pending().len(), 1);
        operator.decide(&owner(), &approval.id, true, 1).unwrap();
        assert!(operator.approvals.pending().is_empty());
        assert_eq!(operator.approvals.count(), 1);
    }
}
