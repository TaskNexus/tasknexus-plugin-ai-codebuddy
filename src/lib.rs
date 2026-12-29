use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value, json};

pub const PLUGIN_ID: &str = "ai_codebuddy";
pub const PROVIDER_KEY: &str = "codebuddy";
pub const DISPLAY_NAME: &str = "CodeBuddy";
pub const DEFAULT_EXECUTABLE: &str = "codebuddy";
pub const SERVICE_NAME: &str = "ai.provider.codebuddy";
pub const MODULE_SERVICE_NAME: &str = "agent.module_provider.ai_codebuddy";
pub const MODULE_ID: &str = "ai.codebuddy";

const NPM_PACKAGE: &str = "@tencent-ai/codebuddy-code";
const STDERR_TAIL_CHARS: usize = 2000;
const SKIP_PERMISSIONS_FLAG: &str = "--dangerously-skip-permissions";
const TURN_USAGE_META_KEY: &str = "codebuddy.ai/turnUsage";

pub fn provider_metadata() -> Value {
    json!({
        "provider": PROVIDER_KEY,
        "display_name": DISPLAY_NAME,
        "icon": "icon-[ri--robot-2-line]",
        "default_executable": DEFAULT_EXECUTABLE,
        "supports_native_session": true,
        "supports_model_override": true,
        "supports_dynamic_mcp": true,
        "supported_presets": {
            "execution_mode": ["read_only", "workspace_edit", "auto"]
        },
        "suggested_models": [
            "default-model",
            "fast-model",
            "balanced-model",
            "primary-model",
            "deep-model"
        ],
        "credential_fields": [
            {
                "key": "CODEBUDDY_API_KEY",
                "label": "API Key",
                "type": "secret",
                "placeholder": "cb-...",
                "description": "留空则使用 Runner HOME 中的 CLI 登录态。"
            },
            {
                "key": "CODEBUDDY_AUTH_TOKEN",
                "label": "Auth Token",
                "type": "secret",
                "placeholder": "兼容中转或企业令牌",
                "description": "兼容中转或企业鉴权令牌（可选）。"
            },
            {
                "key": "CODEBUDDY_BASE_URL",
                "label": "API Base URL",
                "type": "url",
                "placeholder": "https://...",
                "description": "自定义中转或私有化网关地址；留空使用官方默认地址。"
            },
            {
                "key": "CODEBUDDY_INTERNET_ENVIRONMENT",
                "label": "网络环境",
                "type": "select",
                "choices": [
                    {"value": "", "label": "默认"},
                    {"value": "internal", "label": "internal（内网）"},
                    {"value": "iOA", "label": "iOA"}
                ],
                "default": "",
                "description": "企业网络环境标识，留空不注入。"
            }
        ],
        "secret_env_keys": ["CODEBUDDY_API_KEY", "CODEBUDDY_AUTH_TOKEN"],
        "option_fields": [
            {
                "key": "skip_permissions",
                "label": "跳过权限确认",
                "type": "bool",
                "scope": "runtime",
                "default": false,
                "dangerous": true,
                "description": "对应 --dangerously-skip-permissions（-y）。非交互模式无法弹出确认，关闭时需要授权的操作（写文件、执行命令、网络请求）会被直接拒绝；开启后 Agent 可以不经确认执行命令、修改文件（CLI 仍会拒绝它判定为高危的操作），只应在隔离的 Runner 中使用。"
            }
        ]
    })
}

pub fn module_catalog_entries(cli_version: &str) -> Value {
    json!([
        {
            "id": MODULE_ID,
            "name": DISPLAY_NAME,
            "kind": "tool",
            "source_type": "npm",
            "package": NPM_PACKAGE,
            "default_version": cli_version.trim(),
            "bins": { DEFAULT_EXECUTABLE: format!("node_modules/.bin/{DEFAULT_EXECUTABLE}") },
            "check": [DEFAULT_EXECUTABLE, "--version"]
        }
    ])
}

pub fn module_specs_for_agent(agent: &Value, cli_version: &str) -> Result<Value, String> {
    let features = agent
        .get("features")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .any(|feature| feature == "ai")
        })
        .unwrap_or(false);
    if !features {
        return Ok(json!([]));
    }
    let trimmed = cli_version.trim();
    validate_cli_version(trimmed)?;
    if trimmed.is_empty() {
        return Ok(json!([]));
    }
    Ok(json!([
        {
            "id": MODULE_ID,
            "kind": "tool",
            "version": trimmed,
            "requires": ["runtime.node"],
            "bins": { DEFAULT_EXECUTABLE: format!("node_modules/.bin/{DEFAULT_EXECUTABLE}") },
            "entry": [],
            "check": [DEFAULT_EXECUTABLE, "--version"]
        }
    ]))
}

pub fn validate_session_id(session_id: &str) -> Result<(), String> {
    let trimmed = session_id.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > 128 {
        return Err("会话标识格式非法。".to_string());
    }
    if !trimmed.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
    }) {
        return Err("会话标识包含非法字符。".to_string());
    }
    Ok(())
}

pub fn validate_cli_version(version: &str) -> Result<(), String> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > 64 {
        return Err("CLI 版本号长度超过 64 字符限制。".to_string());
    }
    let first = trimmed.chars().next().unwrap();
    if !first.is_ascii_alphanumeric() {
        return Err(format!("CLI 版本号格式无效：{trimmed}"));
    }
    if !trimmed.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '+' | '-')
    }) {
        return Err(format!("CLI 版本号格式无效：{trimmed}"));
    }
    Ok(())
}

fn value_as_trimmed_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.trim().to_string(),
        Some(other) => other.to_string().trim().to_string(),
    }
}

fn value_as_raw_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn value_is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|floating| floating != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

fn parse_bool_option(value: Option<&Value>, field_name: &str) -> Result<bool, String> {
    match value {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(format!("选项 {field_name} 必须是布尔值。")),
        },
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(true),
            "" | "0" | "false" | "no" | "off" => Ok(false),
            _ => Err(format!("选项 {field_name} 必须是布尔值。")),
        },
        _ => Err(format!("选项 {field_name} 必须是布尔值。")),
    }
}

fn parse_string_list(value: Option<&Value>, field_name: &str) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) if text.is_empty() => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items
            .iter()
            .map(|item| value_as_raw_string(Some(item)))
            .collect()),
        _ => Err(format!("{field_name} 必须是字符串列表。")),
    }
}

fn int_or_none(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => {
            if let Some(integer) = number.as_i64() {
                Some(integer)
            } else {
                number.as_f64().map(|floating| floating as i64)
            }
        }
        _ => None,
    }
}

fn tail_chars(text: &str, limit: usize) -> String {
    let stripped = text.trim();
    let count = stripped.chars().count();
    if count <= limit {
        return stripped.to_string();
    }
    stripped.chars().skip(count - limit).collect()
}

fn strip_ansi(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == 0x1B && index + 1 < bytes.len() && bytes[index + 1] == b'[' {
            let mut cursor = index + 2;
            while cursor < bytes.len() && (bytes[cursor].is_ascii_digit() || bytes[cursor] == b';') {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor].is_ascii_alphabetic() {
                index = cursor + 1;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn stringify_tool_output(content: Option<&Value>) -> String {
    match content {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => {
            let mut parts = Vec::with_capacity(blocks.len());
            for block in blocks {
                if let Some(object) = block.as_object() {
                    match object.get("type").and_then(Value::as_str) {
                        Some("text") => parts.push(value_as_raw_string(object.get("text"))),
                        Some("image") => parts.push("[image]".to_string()),
                        _ => parts.push(serde_json::to_string(block).unwrap_or_default()),
                    }
                } else {
                    parts.push(value_as_raw_string(Some(block)));
                }
            }
            parts.join("\n")
        }
        Some(Value::Object(_)) => serde_json::to_string(content.unwrap()).unwrap_or_default(),
        Some(other) => other.to_string(),
    }
}

pub fn resolve_presets(presets: &Value) -> Value {
    let source = presets
        .get("presets")
        .filter(|value| value.is_object())
        .unwrap_or(presets);
    let mut resolved = Map::new();
    match value_as_trimmed_string(source.get("execution_mode")).as_str() {
        "read_only" | "workspace_edit" => {
            resolved.insert("skip_permissions".to_string(), json!(false));
        }
        "auto" => {
            resolved.insert("skip_permissions".to_string(), json!(true));
        }
        _ => {}
    }
    Value::Object(resolved)
}

pub fn build_version_command(executable: Option<&str>) -> Vec<String> {
    let program = executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_EXECUTABLE);
    vec![program.to_string(), "--version".to_string()]
}

pub fn build_list_models_command(executable: Option<&str>) -> Vec<String> {
    let program = executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_EXECUTABLE);
    vec![program.to_string(), "--help".to_string()]
}

pub fn parse_models_output(stdout: &str) -> Vec<String> {
    let cleaned = strip_ansi(stdout);
    let marker = "Currently supported:";
    let Some(marker_index) = cleaned.find(marker) else {
        return Vec::new();
    };
    let rest = &cleaned[marker_index + marker.len()..];
    let trimmed = rest.trim_start();
    let Some(after_open) = trimmed.strip_prefix('(') else {
        return Vec::new();
    };
    let Some(close_index) = after_open.find(')') else {
        return Vec::new();
    };
    let inner = &after_open[..close_index];
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    for item in inner.split(',') {
        let model = item.trim();
        if !model.is_empty() && seen.insert(model.to_string()) {
            models.push(model.to_string());
        }
    }
    models
}

pub fn build_list_models_http_request(payload: &Value) -> Option<Value> {
    let empty_map = Map::new();
    let env = payload
        .get("env")
        .and_then(Value::as_object)
        .or_else(|| payload.as_object())
        .unwrap_or(&empty_map);
    let base_url = value_as_trimmed_string(env.get("CODEBUDDY_BASE_URL"))
        .trim_end_matches('/')
        .to_string();
    let raw_key = value_as_trimmed_string(env.get("CODEBUDDY_API_KEY"));
    let api_key = if raw_key.is_empty() {
        value_as_trimmed_string(env.get("CODEBUDDY_AUTH_TOKEN"))
    } else {
        raw_key
    };
    if base_url.is_empty() || api_key.is_empty() {
        return None;
    }
    let url = if base_url.ends_with("/v1") {
        format!("{base_url}/models")
    } else {
        format!("{base_url}/v1/models")
    };
    Some(json!({
        "url": url,
        "headers": {
            "Accept": "application/json",
            "Authorization": format!("Bearer {api_key}")
        },
        "timeout_seconds": 15
    }))
}

pub fn parse_models_http_response(body: &str) -> Vec<String> {
    let Ok(parsed) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let items = if let Some(array) = parsed.get("data").and_then(Value::as_array) {
        array
    } else if let Some(array) = parsed.as_array() {
        array
    } else {
        return Vec::new();
    };
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let model_id = if let Some(object) = item.as_object() {
            value_as_trimmed_string(object.get("id"))
        } else if let Some(text) = item.as_str() {
            text.trim().to_string()
        } else {
            String::new()
        };
        if !model_id.is_empty() && seen.insert(model_id.clone()) {
            models.push(model_id);
        }
    }
    models
}

pub fn build_command(request: &Value) -> Result<Value, String> {
    let prompt = value_as_raw_string(request.get("prompt"));
    let raw_executable = value_as_trimmed_string(request.get("executable"));
    let executable = if raw_executable.is_empty() {
        DEFAULT_EXECUTABLE.to_string()
    } else {
        raw_executable
    };
    let model = value_as_trimmed_string(request.get("model"));
    let raw_session = value_as_trimmed_string(request.get("native_session_id"));
    let session_id = if raw_session.is_empty() {
        value_as_trimmed_string(request.get("session_id"))
    } else {
        raw_session
    };
    if !session_id.is_empty() {
        validate_session_id(&session_id)?;
    }
    let extra_args = parse_string_list(request.get("extra_args"), "extra_args")?;

    let mut merged_options = Map::new();
    if let Value::Object(preset_options) = resolve_presets(request) {
        for (key, value) in preset_options {
            merged_options.insert(key, value);
        }
    }
    match request.get("options") {
        None | Some(Value::Null) => {}
        Some(Value::Object(explicit)) => {
            for (key, value) in explicit {
                merged_options.insert(key.clone(), value.clone());
            }
        }
        _ => return Err("options 必须是对象。".to_string()),
    }

    let skip_permissions =
        parse_bool_option(merged_options.get("skip_permissions"), "skip_permissions")?;

    let mut argv = vec![
        executable.clone(),
        "-p".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--include-partial-messages".to_string(),
    ];
    if !model.is_empty() {
        argv.push("--model".to_string());
        argv.push(model);
    }
    if !session_id.is_empty() {
        argv.push("--resume".to_string());
        argv.push(session_id);
    }
    if skip_permissions {
        argv.push(SKIP_PERMISSIONS_FLAG.to_string());
    }

    let mut temp_files = Vec::new();
    let mcp_servers = request
        .get("mcp_servers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !mcp_servers.is_empty() {
        let runtime_dir = value_as_trimmed_string(request.get("runtime_dir"))
            .trim_end_matches('/')
            .to_string();
        if runtime_dir.is_empty() {
            return Err("挂载动态 MCP 时缺少 runtime_dir。".to_string());
        }
        let mut mcp_payload = Map::new();
        for server in &mcp_servers {
            let Some(server_object) = server.as_object() else {
                return Err("mcp_servers 中的元素必须是对象。".to_string());
            };
            let server_name = value_as_raw_string(server_object.get("name"));
            let server_url = value_as_raw_string(server_object.get("url"));
            let mut entry = Map::new();
            entry.insert("type".to_string(), json!("http"));
            entry.insert("url".to_string(), json!(server_url));
            if let Some(headers) = server_object.get("headers").and_then(Value::as_object) {
                if !headers.is_empty() {
                    let mut normalized_headers = Map::new();
                    for (header_key, header_value) in headers {
                        normalized_headers.insert(
                            header_key.clone(),
                            json!(value_as_raw_string(Some(header_value))),
                        );
                    }
                    entry.insert("headers".to_string(), Value::Object(normalized_headers));
                }
            }
            mcp_payload.insert(server_name, Value::Object(entry));
        }
        temp_files.push(json!({
            "rel_path": "mcp.json",
            "path": "mcp.json",
            "content": serde_json::to_string(&json!({ "mcpServers": Value::Object(mcp_payload) }))
                .unwrap_or_default(),
            "mode": "0600",
            "scope": "runtime"
        }));
        argv.push("--mcp-config".to_string());
        argv.push(format!("{runtime_dir}/mcp.json"));
    } else {
        let mcp_config_path = value_as_trimmed_string(request.get("mcp_config_path"));
        if !mcp_config_path.is_empty() {
            argv.push("--mcp-config".to_string());
            argv.push(mcp_config_path);
        }
    }

    argv.extend(extra_args);

    let mut env = BTreeMap::new();
    if let Some(caller_env) = request.get("extra_env").and_then(Value::as_object) {
        for (env_key, env_value) in caller_env {
            env.insert(env_key.clone(), value_as_raw_string(Some(env_value)));
        }
    }

    let args: Vec<String> = argv.iter().skip(1).cloned().collect();
    Ok(json!({
        "argv": argv,
        "program": executable,
        "args": args,
        "stdin": prompt,
        "stdin_payload": prompt,
        "env": env,
        "extra_env": env,
        "temp_files": temp_files
    }))
}

pub fn create_parse_state() -> Value {
    json!({
        "session_id": "",
        "error_emitted": false,
        "current_message_id": "",
        "streamed_message_ids": [],
        "partial_seen": false,
        "text_emitted": false,
        "pending_separator": false,
        "held_texts": [],
        "usage": {},
        "last_error": ""
    })
}

fn ensure_parse_state(raw_state: Option<&Value>) -> Map<String, Value> {
    let mut state = create_parse_state().as_object().cloned().unwrap();
    if let Some(Value::Object(provided)) = raw_state {
        for (key, value) in provided {
            state.insert(key.clone(), value.clone());
        }
    }
    state
}

fn emit_session_event(session_id: Option<&Value>, state: &mut Map<String, Value>) -> Vec<Value> {
    let value = value_as_trimmed_string(session_id);
    let existing = state
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if value.is_empty() || !existing.is_empty() {
        return Vec::new();
    }
    state.insert("session_id".to_string(), json!(value));
    vec![json!({ "type": "session", "native_session_id": value })]
}

fn mark_streamed(state: &mut Map<String, Value>) {
    state.insert("partial_seen".to_string(), json!(true));
    let message_id = value_as_raw_string(state.get("current_message_id"));
    if message_id.is_empty() {
        return;
    }
    let streamed = state
        .entry("streamed_message_ids".to_string())
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .unwrap();
    if !streamed
        .iter()
        .any(|existing| existing.as_str() == Some(message_id.as_str()))
    {
        streamed.push(json!(message_id));
    }
}

fn emit_text_delta(text: &str, state: &mut Map<String, Value>) -> Value {
    let pending = state
        .get("pending_separator")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let output_text = if pending {
        state.insert("pending_separator".to_string(), json!(false));
        format!("\n\n{text}")
    } else {
        text.to_string()
    };
    state.insert("text_emitted".to_string(), json!(true));
    json!({ "type": "delta", "text": output_text })
}

fn emit_block_text_delta(text: &str, state: &mut Map<String, Value>) -> Value {
    if state
        .get("text_emitted")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        state.insert("pending_separator".to_string(), json!(true));
    }
    emit_text_delta(text, state)
}

fn flush_held_texts(state: &mut Map<String, Value>) -> Vec<Value> {
    let held: Vec<String> = state
        .get("held_texts")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    state.insert("held_texts".to_string(), json!([]));
    held.into_iter()
        .map(|text| emit_block_text_delta(&text, state))
        .collect()
}

fn handle_stream_event(payload: &Map<String, Value>, state: &mut Map<String, Value>) -> Vec<Value> {
    let Some(event) = payload.get("event").and_then(Value::as_object) else {
        return Vec::new();
    };
    if value_is_truthy(payload.get("parent_tool_use_id")) {
        return Vec::new();
    }
    match event.get("type").and_then(Value::as_str) {
        Some("message_start") => {
            let message_id = event
                .get("message")
                .and_then(Value::as_object)
                .map(|message| value_as_raw_string(message.get("id")))
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| value_as_raw_string(payload.get("_messageId")));
            state.insert("current_message_id".to_string(), json!(message_id));
            Vec::new()
        }
        Some("content_block_start") => {
            let block_type = event
                .get("content_block")
                .and_then(Value::as_object)
                .and_then(|block| block.get("type"))
                .and_then(Value::as_str);
            let text_emitted = state
                .get("text_emitted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if block_type == Some("text") && text_emitted {
                state.insert("pending_separator".to_string(), json!(true));
            }
            Vec::new()
        }
        Some("content_block_delta") => {
            let frame_message_id = value_as_raw_string(payload.get("_messageId"));
            if !frame_message_id.is_empty() {
                state.insert("current_message_id".to_string(), json!(frame_message_id));
            }
            let Some(delta) = event.get("delta").and_then(Value::as_object) else {
                return Vec::new();
            };
            match delta.get("type").and_then(Value::as_str) {
                Some("text_delta") => {
                    mark_streamed(state);
                    let text = value_as_raw_string(delta.get("text"));
                    if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![emit_text_delta(&text, state)]
                    }
                }
                Some("thinking_delta") => {
                    mark_streamed(state);
                    let thinking = value_as_raw_string(delta.get("thinking"));
                    if thinking.is_empty() {
                        Vec::new()
                    } else {
                        vec![json!({ "type": "thought", "text": thinking })]
                    }
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

fn build_tool_result_event(block: &Map<String, Value>) -> Value {
    let raw_id = value_as_raw_string(block.get("tool_use_id"));
    let id = if raw_id.is_empty() {
        value_as_raw_string(block.get("id"))
    } else {
        raw_id
    };
    json!({
        "type": "tool_result",
        "id": id,
        "output": stringify_tool_output(block.get("content")),
        "is_error": value_is_truthy(block.get("is_error"))
    })
}

fn handle_assistant(payload: &Map<String, Value>, state: &mut Map<String, Value>) -> Vec<Value> {
    let Some(message) = payload.get("message").and_then(Value::as_object) else {
        return Vec::new();
    };
    let Some(content) = message.get("content").and_then(Value::as_array) else {
        return Vec::new();
    };
    let is_subagent = value_is_truthy(payload.get("parent_tool_use_id"));
    let frame_message_id = value_as_raw_string(payload.get("_messageId"));
    let body_message_id = value_as_raw_string(message.get("id"));
    let mut message_ids = HashSet::new();
    if !body_message_id.is_empty() {
        message_ids.insert(body_message_id);
    }
    if !frame_message_id.is_empty() {
        message_ids.insert(frame_message_id.clone());
    }
    let already_streamed = if !message_ids.is_empty() {
        state
            .get("streamed_message_ids")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|streamed| message_ids.contains(streamed))
            })
    } else {
        state
            .get("partial_seen")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let cli_generated = frame_message_id.is_empty();

    let mut events = Vec::new();
    for block_value in content {
        let Some(block) = block_value.as_object() else {
            continue;
        };
        let block_type = value_as_raw_string(block.get("type"));
        match block_type.as_str() {
            "text" => {
                let text = value_as_raw_string(block.get("text"));
                if text.is_empty() || already_streamed || is_subagent {
                    continue;
                }
                if cli_generated {
                    state
                        .entry("held_texts".to_string())
                        .or_insert_with(|| json!([]))
                        .as_array_mut()
                        .unwrap()
                        .push(json!(text));
                } else {
                    events.push(emit_block_text_delta(&text, state));
                }
            }
            "thinking" => {
                let thinking = value_as_raw_string(block.get("thinking"));
                if !thinking.is_empty() && !already_streamed && !is_subagent {
                    events.push(json!({ "type": "thought", "text": thinking }));
                }
            }
            "tool_use" | "server_tool_use" | "mcp_tool_use" => {
                events.extend(flush_held_texts(state));
                let name = value_as_raw_string(block.get("name"));
                let tool_name = if name.is_empty() {
                    block_type.clone()
                } else {
                    name
                };
                let input = block
                    .get("input")
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                events.push(json!({
                    "type": "tool_call",
                    "id": value_as_raw_string(block.get("id")),
                    "name": tool_name,
                    "input": input
                }));
            }
            _ if block_type.ends_with("_tool_result") => {
                events.extend(flush_held_texts(state));
                events.push(build_tool_result_event(block));
            }
            _ => {}
        }
    }
    events
}

fn handle_user(payload: &Map<String, Value>) -> Vec<Value> {
    let Some(message) = payload.get("message").and_then(Value::as_object) else {
        return Vec::new();
    };
    let Some(content) = message.get("content").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut events = Vec::new();
    for block_value in content {
        if let Some(block) = block_value.as_object() {
            if block.get("type").and_then(Value::as_str) == Some("tool_result") {
                events.push(build_tool_result_event(block));
            }
        }
    }
    events
}

fn extract_turn_usage<'a>(payload: &'a Map<String, Value>) -> Option<&'a Map<String, Value>> {
    payload
        .get("_meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get(TURN_USAGE_META_KEY))
        .and_then(Value::as_object)
        .and_then(|turn_usage| turn_usage.get("total"))
        .and_then(Value::as_object)
        .and_then(|total| total.get("usage"))
        .and_then(Value::as_object)
}

fn build_usage_event(payload: &Map<String, Value>) -> Option<Value> {
    let empty_map = Map::new();
    let usage = extract_turn_usage(payload)
        .or_else(|| payload.get("usage").and_then(Value::as_object))
        .unwrap_or(&empty_map);
    let mut fields = Map::new();
    let input_tokens = int_or_none(usage.get("input_tokens"));
    let cache_creation = int_or_none(usage.get("cache_creation_input_tokens"));
    let cache_read = int_or_none(usage.get("cache_read_input_tokens"));
    let output_tokens = int_or_none(usage.get("output_tokens"));
    if input_tokens.is_some() || cache_creation.is_some() || cache_read.is_some() {
        let mut total_input = input_tokens.unwrap_or(0);
        let cached = cache_read.unwrap_or(0) + cache_creation.unwrap_or(0);
        if total_input < cached {
            total_input += cached;
        }
        fields.insert("input_tokens".to_string(), json!(total_input));
    }
    if let Some(output) = output_tokens {
        fields.insert("output_tokens".to_string(), json!(output));
    }
    if let Some(cached) = cache_read {
        fields.insert("cache_read_tokens".to_string(), json!(cached));
    }
    if let Some(cost) = payload.get("total_cost_usd").and_then(Value::as_f64) {
        if cost > 0.0 {
            fields.insert("cost_usd".to_string(), json!(cost));
        }
    }
    if let Some(duration) = int_or_none(payload.get("duration_ms")) {
        fields.insert("duration_ms".to_string(), json!(duration));
    }
    if fields.is_empty() {
        return None;
    }
    let mut event = Map::new();
    event.insert("type".to_string(), json!("usage"));
    for (key, value) in fields {
        event.insert(key, value);
    }
    Some(Value::Object(event))
}

fn handle_result(payload: &Map<String, Value>, state: &mut Map<String, Value>) -> Vec<Value> {
    let mut events = emit_session_event(payload.get("session_id"), state);
    let subtype = value_as_raw_string(payload.get("subtype"));
    let is_error = value_is_truthy(payload.get("is_error")) || subtype.starts_with("error");
    let result_text = payload.get("result").and_then(Value::as_str);
    if is_error {
        let mut messages: Vec<String> = payload
            .get("errors")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| value_as_trimmed_string(Some(item)))
                    .filter(|text| !text.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if messages.is_empty() {
            if let Some(text) = result_text.map(str::trim).filter(|text| !text.is_empty()) {
                messages.push(text.to_string());
            }
        }
        let filtered_held: Vec<Value> = state
            .get("held_texts")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| {
                        let trimmed = item.as_str().unwrap_or("").trim();
                        !messages.iter().any(|error_item| error_item == trimmed)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        state.insert("held_texts".to_string(), Value::Array(filtered_held));
        events.extend(flush_held_texts(state));
        let message = if messages.is_empty() {
            let reason = if subtype.is_empty() {
                "error"
            } else {
                subtype.as_str()
            };
            format!("{DISPLAY_NAME} 运行失败（{reason}）。")
        } else {
            messages.join("; ")
        };
        state.insert("error_emitted".to_string(), json!(true));
        state.insert("last_error".to_string(), json!(message));
        events.push(json!({ "type": "error", "message": message }));
    } else {
        events.extend(flush_held_texts(state));
        if let Some(text) = result_text {
            events.push(json!({ "type": "message", "text": text }));
        }
    }

    if let Some(usage_event) = build_usage_event(payload) {
        if let Some(usage_object) = usage_event.as_object() {
            let mut stored_usage = Map::new();
            for (key, value) in usage_object {
                if key != "type" {
                    stored_usage.insert(key.clone(), value.clone());
                }
            }
            state.insert("usage".to_string(), Value::Object(stored_usage));
        }
        events.push(usage_event);
    }
    events
}

pub fn parse_stdout_line(line: &str, raw_state: Option<&Value>) -> (Vec<Value>, Value) {
    let mut state = ensure_parse_state(raw_state);
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return (Vec::new(), Value::Object(state));
    }
    let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(trimmed) else {
        return (Vec::new(), Value::Object(state));
    };
    let events = match payload.get("type").and_then(Value::as_str) {
        Some("system") => {
            if payload.get("subtype").and_then(Value::as_str) == Some("init") {
                emit_session_event(payload.get("session_id"), &mut state)
            } else {
                Vec::new()
            }
        }
        Some("result") => handle_result(&payload, &mut state),
        Some("stream_event") => {
            let mut events = flush_held_texts(&mut state);
            events.extend(handle_stream_event(&payload, &mut state));
            events
        }
        Some("assistant") => {
            let mut events = flush_held_texts(&mut state);
            events.extend(handle_assistant(&payload, &mut state));
            events
        }
        Some("user") => {
            let mut events = flush_held_texts(&mut state);
            events.extend(handle_user(&payload));
            events
        }
        _ => Vec::new(),
    };
    (events, Value::Object(state))
}

pub fn finalize_stream(return_code: i64, stderr_text: &str, raw_state: Option<&Value>) -> Value {
    let mut state = ensure_parse_state(raw_state);
    let mut events = flush_held_texts(&mut state);
    let error_emitted = state
        .get("error_emitted")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if return_code != 0 && !error_emitted {
        let tail = tail_chars(stderr_text, STDERR_TAIL_CHARS);
        let message = if tail.is_empty() {
            format!("{DISPLAY_NAME} 进程异常退出（退出码 {return_code}）。")
        } else {
            tail
        };
        state.insert("error_emitted".to_string(), json!(true));
        state.insert("last_error".to_string(), json!(message));
        events.push(json!({ "type": "error", "message": message }));
    }
    let native_session_id = value_as_raw_string(state.get("session_id"));
    let usage = state.get("usage").cloned().unwrap_or_else(|| json!({}));
    let error_summary = value_as_raw_string(state.get("last_error"));
    json!({
        "events": events,
        "state": Value::Object(state),
        "native_session_id": native_session_id,
        "usage": usage,
        "error": error_summary
    })
}

fn extract_cli_version_field(payload: &Value) -> Result<String, String> {
    let config = payload.get("config").unwrap_or(payload);
    let raw = match config.get("cli_version") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.trim().to_string(),
        _ => return Err("cli_version 必须是字符串。".to_string()),
    };
    validate_cli_version(&raw)?;
    Ok(raw)
}

pub fn dispatch_json(method: &str, payload: &Value) -> Result<Value, String> {
    match method {
        "get_metadata" => Ok(provider_metadata()),
        "resolve_presets" => Ok(resolve_presets(payload)),
        "build_version_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_version_command(executable) }))
        }
        "build_command" => build_command(payload),
        "create_parse_state" => Ok(create_parse_state()),
        "parse_stdout_line" => {
            let line = payload.get("line").and_then(Value::as_str).unwrap_or("");
            let (events, state) = parse_stdout_line(line, payload.get("state"));
            Ok(json!({ "events": events, "state": state }))
        }
        "finalize" => {
            let return_code = payload
                .get("exit_code")
                .or_else(|| payload.get("return_code"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let stderr_text = payload
                .get("stderr")
                .or_else(|| payload.get("stderr_text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            Ok(finalize_stream(
                return_code,
                stderr_text,
                payload.get("state"),
            ))
        }
        "build_auth_login_command"
        | "build_auth_status_command"
        | "build_auth_logout_command"
        | "parse_auth_output"
        | "parse_auth_status" => Err("CodeBuddy 不支持浏览器 OAuth 登录。".to_string()),
        "build_list_models_command" | "build_models_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_list_models_command(executable) }))
        }
        "parse_models_output" => {
            let stdout = payload.get("stdout").and_then(Value::as_str).unwrap_or("");
            Ok(json!({ "models": parse_models_output(stdout) }))
        }
        "build_list_models_http_request" => match build_list_models_http_request(payload) {
            Some(spec) => Ok(spec),
            None => Ok(Value::Null),
        },
        "parse_models_http_response" => {
            let body = payload.get("body").and_then(Value::as_str).unwrap_or("");
            Ok(json!({ "models": parse_models_http_response(body) }))
        }
        "list_models" => {
            if let Some(body) = payload.get("body").and_then(Value::as_str) {
                return Ok(json!({ "models": parse_models_http_response(body) }));
            }
            if let Some(stdout) = payload.get("stdout").and_then(Value::as_str) {
                return Ok(json!({ "models": parse_models_output(stdout) }));
            }
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({
                "models": [],
                "command": build_list_models_command(executable),
                "http_request": build_list_models_http_request(payload)
            }))
        }
        "get_module_catalog" => {
            let cli_version = extract_cli_version_field(payload)?;
            Ok(module_catalog_entries(&cli_version))
        }
        "get_module_specs" => {
            let empty_agent = json!({});
            let agent = payload.get("agent").unwrap_or(&empty_agent);
            let version_source = payload
                .get("cli_version")
                .or_else(|| payload.pointer("/config/cli_version"))
                .or_else(|| agent.get("cli_version"));
            let cli_version = value_as_trimmed_string(version_source);
            module_specs_for_agent(agent, &cli_version)
        }
        "set_module_version" => {
            let module_id = value_as_trimmed_string(payload.get("module_id"));
            if module_id != MODULE_ID {
                return Err(format!("不支持更新模块：{module_id}"));
            }
            let raw_version = match payload.get("version") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(text)) => text.trim().to_string(),
                _ => return Err("cli_version 必须是字符串。".to_string()),
            };
            validate_cli_version(&raw_version)?;
            Ok(json!({
                "module_id": MODULE_ID,
                "version": raw_version,
                "config": { "cli_version": raw_version },
                "sync_agents": { "feature": "ai", "status": "ONLINE" }
            }))
        }
        "validate_global_config" => {
            let cli_version = extract_cli_version_field(payload)?;
            Ok(json!({
                "valid": true,
                "cli_version": cli_version,
                "config": { "cli_version": cli_version }
            }))
        }
        "config_after_save" | "after_save" => {
            let cli_version = extract_cli_version_field(payload)?;
            Ok(json!({
                "ok": true,
                "plugin_id": PLUGIN_ID,
                "module_id": MODULE_ID,
                "cli_version": cli_version,
                "config": { "cli_version": cli_version },
                "sync_agents": { "feature": "ai", "status": "ONLINE" }
            }))
        }
        other => Err(format!("不支持的 AI Provider Wasm 方法：{other}")),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_alloc(length: i32) -> i32 {
    let size = length.max(0) as usize;
    let mut buffer = vec![0u8; size].into_boxed_slice();
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer as usize as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_dealloc(pointer: i32, length: i32) {
    let size = length.max(0) as usize;
    if pointer == 0 || size == 0 {
        return;
    }
    unsafe {
        let _ = Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            pointer as usize as *mut u8,
            size,
        ));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_invoke(pointer: i32, length: i32) -> i64 {
    let input_bytes = if pointer == 0 || length <= 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(pointer as usize as *const u8, length as usize) }
    };
    let envelope: Value = match serde_json::from_slice(input_bytes) {
        Ok(value) => value,
        Err(error) => {
            return write_wasm_response(&json!({
                "ok": false,
                "error": format!("解析调用参数失败：{error}")
            }));
        }
    };
    let method = envelope
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let payload = envelope.get("payload").cloned().unwrap_or(Value::Null);
    let response = match dispatch_json(method, &payload) {
        Ok(data) => json!({ "ok": true, "data": data }),
        Err(error) => json!({ "ok": false, "error": error }),
    };
    write_wasm_response(&response)
}

fn write_wasm_response(value: &Value) -> i64 {
    let mut encoded = serde_json::to_vec(value).unwrap_or_default();
    encoded.shrink_to_fit();
    let mut exact = encoded.into_boxed_slice();
    let output_length = exact.len() as u64;
    let output_pointer = exact.as_mut_ptr() as usize as u64;
    std::mem::forget(exact);
    ((output_pointer << 32) | (output_length & 0xFFFF_FFFF)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const AUTH_SESSION_ID: &str = "01a254fa-964f-74bb-99f2-f697b4c5fb6f";
    const AUTH_TOOL_SESSION_ID: &str = "01a254ff-07ae-7b67-bb89-4613e62036c8";
    const AUTH_ERROR: &str =
        "Authentication required. Please use /login command to sign in to your account";
    const DOC_SESSION_ID: &str = "01a25510-3c2e-7a41-9d0b-5f6e7a8b9c01";
    const DOC_TOOL_SESSION_ID: &str = "01a25512-1f00-7d44-8b5c-334455667788";

    fn fixture_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("backend")
            .join("tasknexus_ai_codebuddy")
            .join("fixtures")
            .join(name)
    }

    fn parse_lines(lines: &[&str]) -> (Vec<Value>, Value) {
        let mut state = dispatch_json("create_parse_state", &json!({})).unwrap();
        let mut events = Vec::new();
        for line in lines {
            let step = dispatch_json(
                "parse_stdout_line",
                &json!({ "line": line, "state": state }),
            )
            .unwrap();
            events.extend(step["events"].as_array().unwrap().clone());
            state = step["state"].clone();
        }
        (events, state)
    }

    fn parse_fixture(name: &str) -> (Vec<Value>, Value) {
        let content = std::fs::read_to_string(fixture_path(name)).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        parse_lines(&lines)
    }

    fn events_of<'a>(events: &'a [Value], event_type: &str) -> Vec<&'a Value> {
        events
            .iter()
            .filter(|event| event.get("type").and_then(Value::as_str) == Some(event_type))
            .collect()
    }

    fn joined_text(events: &[Value], event_type: &str) -> String {
        events_of(events, event_type)
            .into_iter()
            .filter_map(|event| event.get("text").and_then(Value::as_str))
            .collect()
    }

    #[test]
    fn metadata_includes_icon_and_dangerous_skip_permissions() {
        let metadata = dispatch_json("get_metadata", &json!({})).unwrap();
        assert_eq!(metadata["provider"], json!("codebuddy"));
        assert_eq!(metadata["display_name"], json!("CodeBuddy"));
        assert_eq!(metadata["icon"], json!("icon-[ri--robot-2-line]"));
        assert_eq!(
            metadata["secret_env_keys"],
            json!(["CODEBUDDY_API_KEY", "CODEBUDDY_AUTH_TOKEN"])
        );
        let option = &metadata["option_fields"][0];
        assert_eq!(option["key"], json!("skip_permissions"));
        assert_eq!(option["dangerous"], json!(true));
        assert_eq!(option["default"], json!(false));
        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "auto" })).unwrap(),
            json!({ "skip_permissions": true })
        );
        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "read_only" })).unwrap(),
            json!({ "skip_permissions": false })
        );
    }

    #[test]
    fn build_command_generates_mcp_json_and_validates_options() {
        let command = dispatch_json(
            "build_command",
            &json!({
                "prompt": "hi",
                "model": "deep-model",
                "native_session_id": AUTH_SESSION_ID,
                "runtime_dir": "/data/workspaces/1/.tn_runtime/9",
                "options": { "skip_permissions": true },
                "mcp_servers": [
                    {
                        "name": "gat",
                        "transport": "http",
                        "url": "http://backend:8000/mcp",
                        "headers": { "Authorization": "Bearer secret-token" }
                    }
                ],
                "extra_args": ["--max-turns", "20"]
            }),
        )
        .unwrap();
        assert_eq!(
            command["argv"],
            json!([
                "codebuddy",
                "-p",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--model",
                "deep-model",
                "--resume",
                AUTH_SESSION_ID,
                "--dangerously-skip-permissions",
                "--mcp-config",
                "/data/workspaces/1/.tn_runtime/9/mcp.json",
                "--max-turns",
                "20"
            ])
        );
        let temp_files = command["temp_files"].as_array().unwrap();
        assert_eq!(temp_files.len(), 1);
        assert_eq!(temp_files[0]["rel_path"], json!("mcp.json"));
        assert_eq!(temp_files[0]["path"], json!("mcp.json"));
        assert_eq!(temp_files[0]["scope"], json!("runtime"));
        let mcp_json: Value =
            serde_json::from_str(temp_files[0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(mcp_json["mcpServers"]["gat"]["url"], json!("http://backend:8000/mcp"));

        let compat = dispatch_json(
            "build_command",
            &json!({
                "model": "probe-model",
                "session_id": "sess_wasm_1",
                "prompt": "ping",
                "execution_mode": "auto"
            }),
        )
        .unwrap();
        assert_eq!(compat["program"], json!("codebuddy"));
        assert!(compat["args"].as_array().unwrap().iter().any(|item| item == "sess_wasm_1"));

        assert!(
            dispatch_json(
                "build_command",
                &json!({ "options": { "skip_permissions": "maybe" } })
            )
            .is_err()
        );
        assert!(
            dispatch_json(
                "build_command",
                &json!({ "mcp_servers": [{ "name": "gat", "url": "http://localhost/mcp" }] })
            )
            .is_err()
        );
    }

    #[test]
    fn parses_recorded_auth_error_fixtures_with_held_texts_dedup() {
        let (events, state) = parse_fixture("first_turn_auth_error.jsonl");
        assert_eq!(
            events_of(&events, "session"),
            vec![&json!({ "type": "session", "native_session_id": AUTH_SESSION_ID })]
        );
        assert!(events_of(&events, "delta").is_empty());
        assert!(events_of(&events, "message").is_empty());
        assert_eq!(
            events_of(&events, "error"),
            vec![&json!({ "type": "error", "message": AUTH_ERROR })]
        );
        assert_eq!(
            events_of(&events, "usage"),
            vec![&json!({
                "type": "usage",
                "input_tokens": 0,
                "output_tokens": 0,
                "cache_read_tokens": 0,
                "duration_ms": 74
            })]
        );
        assert!(events_of(&events, "usage")[0].get("cost_usd").is_none());
        assert_eq!(
            dispatch_json(
                "finalize",
                &json!({ "state": state, "exit_code": 1, "stderr": "boom" })
            )
            .unwrap()["events"],
            json!([])
        );

        let (resume_events, _) = parse_fixture("resume_auth_error.jsonl");
        assert_eq!(
            events_of(&resume_events, "session")[0]["native_session_id"],
            json!(AUTH_SESSION_ID)
        );
        assert!(events_of(&resume_events, "delta").is_empty());

        let (tool_events, _) = parse_fixture("tool_call_auth_error.jsonl");
        assert_eq!(
            events_of(&tool_events, "session")[0]["native_session_id"],
            json!(AUTH_TOOL_SESSION_ID)
        );
        assert_eq!(events_of(&tool_events, "error").len(), 1);
    }

    #[test]
    fn parses_doc_fixtures_turn_usage_and_finalize_flush() {
        let (first_events, _) = parse_fixture("doc_first_turn.jsonl");
        assert_eq!(
            events_of(&first_events, "session")[0]["native_session_id"],
            json!(DOC_SESSION_ID)
        );
        assert_eq!(
            joined_text(&first_events, "thought"),
            "The user wants exactly \"OK\"."
        );
        assert_eq!(joined_text(&first_events, "delta"), "OK");

        let (resume_events, _) = parse_fixture("doc_resume.jsonl");
        let usage = events_of(&resume_events, "usage")[0];
        assert_eq!(usage["input_tokens"], json!(18301));
        assert_eq!(usage["output_tokens"], json!(9));
        assert_eq!(usage["cache_read_tokens"], json!(18176));
        assert!(usage.get("cost_usd").is_none());

        let (tool_events, _) = parse_fixture("doc_tool_call.jsonl");
        assert_eq!(
            events_of(&tool_events, "session")[0]["native_session_id"],
            json!(DOC_TOOL_SESSION_ID)
        );
        assert_eq!(
            joined_text(&tool_events, "delta"),
            "I'll list the files in the current directory.\n\nDONE"
        );
        assert_eq!(events_of(&tool_events, "usage")[0]["input_tokens"], json!(18410 + 18520));
        assert_eq!(events_of(&tool_events, "usage")[0]["output_tokens"], json!(44));

        let cli_hint = serde_json::to_string(&json!({
            "type": "assistant",
            "message": { "id": "e-1", "content": [{ "type": "text", "text": "半截提示" }] }
        }))
        .unwrap();
        let (held_events, held_state) = parse_lines(&[&cli_hint]);
        assert!(held_events.is_empty());
        let finalized = dispatch_json(
            "finalize",
            &json!({ "state": held_state, "exit_code": 2, "stderr": "crashed" }),
        )
        .unwrap();
        let flushed = finalized["events"].as_array().unwrap();
        assert_eq!(flushed.len(), 2);
        assert_eq!(flushed[0], json!({ "type": "delta", "text": "半截提示" }));
        assert_eq!(flushed[1], json!({ "type": "error", "message": "crashed" }));

        let anthropic_usage_line = serde_json::to_string(&json!({
            "type": "result",
            "subtype": "success",
            "is_error": false,
            "result": "ok",
            "total_cost_usd": 0,
            "_meta": {
                "codebuddy.ai/turnUsage": {
                    "total": {
                        "usage": {
                            "input_tokens": 3,
                            "output_tokens": 5,
                            "cache_read_input_tokens": 900,
                            "cache_creation_input_tokens": 40
                        }
                    }
                }
            }
        }))
        .unwrap();
        let (anthropic_events, _) = parse_lines(&[&anthropic_usage_line]);
        let anthropic_usage = events_of(&anthropic_events, "usage")[0];
        assert_eq!(anthropic_usage["input_tokens"], json!(943));
        assert!(anthropic_usage.get("cost_usd").is_none());
    }

    #[test]
    fn models_and_module_provider_rpcs() {
        assert_eq!(
            dispatch_json("build_list_models_command", &json!({})).unwrap(),
            json!({ "argv": ["codebuddy", "--help"] })
        );
        let help_output = "Options:\n  --model <model>  Model for the current session. Currently supported:\n                   (default-model, deep-model, fast-model, deep-model)\n";
        assert_eq!(
            dispatch_json("parse_models_output", &json!({ "stdout": help_output })).unwrap(),
            json!({ "models": ["default-model", "deep-model", "fast-model"] })
        );

        let http_spec = dispatch_json(
            "build_list_models_http_request",
            &json!({
                "env": {
                    "CODEBUDDY_BASE_URL": "https://cb-proxy.example.com",
                    "CODEBUDDY_API_KEY": "cb-key"
                }
            }),
        )
        .unwrap();
        assert_eq!(
            http_spec["url"],
            json!("https://cb-proxy.example.com/v1/models")
        );
        assert_eq!(
            http_spec["headers"]["Authorization"],
            json!("Bearer cb-key")
        );

        let catalog = dispatch_json("get_module_catalog", &json!({})).unwrap();
        assert!(catalog.is_array());
        assert_eq!(catalog[0]["id"], json!("ai.codebuddy"));
        assert_eq!(catalog[0]["package"], json!("@tencent-ai/codebuddy-code"));

        let specs = dispatch_json(
            "get_module_specs",
            &json!({ "agent": { "features": ["ai"] }, "cli_version": "2.190.0" }),
        )
        .unwrap();
        assert_eq!(specs[0]["requires"], json!(["runtime.node"]));
        assert_eq!(
            dispatch_json(
                "set_module_version",
                &json!({ "module_id": "ai.codebuddy", "version": "2.190.0" })
            )
            .unwrap()["version"],
            json!("2.190.0")
        );
        assert_eq!(
            dispatch_json(
                "config_after_save",
                &json!({ "config": { "cli_version": "2.190.0" } })
            )
            .unwrap()["ok"],
            json!(true)
        );
    }

    #[test]
    fn held_texts_edge_cases_frame_message_id_and_bool_variants() {
        let cli_hint = serde_json::to_string(&json!({
            "type": "assistant",
            "message": { "id": "e-1", "content": [{ "type": "text", "text": "CLI 提示" }] }
        }))
        .unwrap();
        let model_reply = serde_json::to_string(&json!({
            "type": "assistant",
            "_messageId": "g-2",
            "message": { "id": "g-2", "content": [{ "type": "text", "text": "模型正文" }] }
        }))
        .unwrap();
        let (flushed_events, _) = parse_lines(&[&cli_hint, &model_reply]);
        assert_eq!(joined_text(&flushed_events, "delta"), "CLI 提示\n\n模型正文");

        let mismatched_error = serde_json::to_string(&json!({
            "type": "result",
            "subtype": "error_during_execution",
            "is_error": true,
            "errors": ["Something else"]
        }))
        .unwrap();
        let (kept_events, _) = parse_lines(&[&cli_hint, &mismatched_error]);
        assert_eq!(joined_text(&kept_events, "delta"), "CLI 提示");
        assert_eq!(
            events_of(&kept_events, "error"),
            vec![&json!({ "type": "error", "message": "Something else" })]
        );

        let stream_start = serde_json::to_string(&json!({
            "type": "stream_event",
            "_messageId": "g-7",
            "event": { "type": "message_start", "message": {} }
        }))
        .unwrap();
        let stream_delta = serde_json::to_string(&json!({
            "type": "stream_event",
            "_messageId": "g-7",
            "event": { "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "流式" } }
        }))
        .unwrap();
        let duplicate_assistant = serde_json::to_string(&json!({
            "type": "assistant",
            "_messageId": "g-7",
            "message": { "id": "g-7", "content": [{ "type": "text", "text": "流式" }] }
        }))
        .unwrap();
        let (dedup_events, _) = parse_lines(&[&stream_start, &stream_delta, &duplicate_assistant]);
        assert_eq!(joined_text(&dedup_events, "delta"), "流式");

        for truthy in [json!(true), json!(1), json!("true"), json!("1"), json!("yes"), json!("on")] {
            let built = dispatch_json(
                "build_command",
                &json!({ "prompt": "hi", "options": { "skip_permissions": truthy } }),
            )
            .unwrap();
            assert_eq!(
                built["argv"].as_array().unwrap().last().unwrap(),
                "--dangerously-skip-permissions"
            );
        }

        assert!(dispatch_json("build_auth_login_command", &json!({})).is_err());
        assert_eq!(
            dispatch_json(
                "build_list_models_http_request",
                &json!({ "env": { "CODEBUDDY_API_KEY": "cb-key" } })
            )
            .unwrap(),
            Value::Null
        );
    }
}
