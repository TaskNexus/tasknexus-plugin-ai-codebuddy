"""CodeBuddy Code（WorkBuddy Code）CLI 适配器（只依赖标准库，契约见底座 docs/RUNTIME_CONTRACT.md 第 1 节）。

实测版本：@tencent-ai/codebuddy-code 2.190.0（--help、未登录时的首轮 / 续聊输出为真实录制）。

命令：
    codebuddy -p --output-format stream-json --include-partial-messages
              [--model <m>] [--resume <session_id>] [--dangerously-skip-permissions] [extra_args...]
prompt 通过 stdin 传入（``-p`` 不带 prompt 参数时从 stdin 读取，已实测）。

stream-json 与 Claude Code 的格式对齐（system/init、stream_event、assistant、user、result），差异：
- 未登录、鉴权失败等错误时退出码仍为 0，先输出一条内容为错误文本的 assistant 消息（没有 ``_messageId``），
  再输出 ``result``（``is_error=true``、``subtype=error_during_execution``、错误在 ``errors`` 列表）。
- ``result.usage`` 是整个会话的累计用量；本轮用量在 ``result._meta["codebuddy.ai/turnUsage"].total.usage``。
- ``usage.input_tokens`` 已包含缓存命中（OpenAI 口径），``total_cost_usd`` 恒为 0（计费单位是 credits）。
"""

from __future__ import annotations

import copy
import json
import re
import urllib.error
import urllib.request
from typing import Any

PROVIDER_KEY = "codebuddy"
SERVICE_NAME = f"ai.provider.{PROVIDER_KEY}"
DISPLAY_NAME = "CodeBuddy（WorkBuddy Code）"
DEFAULT_EXECUTABLE = "codebuddy"
STDERR_TAIL_CHARS = 2000
SKIP_PERMISSIONS_FLAG = "--dangerously-skip-permissions"
TURN_USAGE_META_KEY = "codebuddy.ai/turnUsage"

_TRUE_STRINGS = ("1", "true", "yes", "on")
_FALSE_STRINGS = ("", "0", "false", "no", "off")

_METADATA: dict[str, Any] = {
    "provider": PROVIDER_KEY,
    "display_name": DISPLAY_NAME,
    "icon": "icon-[ri--robot-2-line]",
    "default_executable": DEFAULT_EXECUTABLE,
    "supports_native_session": True,
    "supports_model_override": True,
    "supports_dynamic_mcp": True,
    "supported_presets": {
        "execution_mode": ["read_only", "workspace_edit", "auto"],
    },
    "suggested_models": ["default-model", "fast-model", "balanced-model", "primary-model", "deep-model"],
    "credential_fields": [
        {
            "key": "CODEBUDDY_API_KEY",
            "label": "API Key",
            "type": "secret",
            "placeholder": "cb-...",
            "description": "留空则使用 Runner HOME 中的 CLI 登录态。",
        },
        {
            "key": "CODEBUDDY_AUTH_TOKEN",
            "label": "Auth Token",
            "type": "secret",
            "placeholder": "兼容中转或企业令牌",
            "description": "兼容中转或企业鉴权令牌（可选）。",
        },
        {
            "key": "CODEBUDDY_BASE_URL",
            "label": "API Base URL",
            "type": "url",
            "placeholder": "https://...",
            "description": "自定义中转或私有化网关地址；留空使用官方默认地址。",
        },
        {
            "key": "CODEBUDDY_INTERNET_ENVIRONMENT",
            "label": "网络环境",
            "type": "select",
            "choices": [
                {"value": "", "label": "默认"},
                {"value": "internal", "label": "internal（内网）"},
                {"value": "iOA", "label": "iOA"},
            ],
            "default": "",
            "description": "企业网络环境标识，留空不注入。",
        },
    ],
    "secret_env_keys": ["CODEBUDDY_API_KEY", "CODEBUDDY_AUTH_TOKEN"],
    "option_fields": [
        {
            "key": "skip_permissions",
            "label": "跳过权限确认",
            "type": "bool",
            "scope": "runtime",
            "default": False,
            "dangerous": True,
            "description": (
                "对应 --dangerously-skip-permissions（-y）。非交互模式无法弹出确认，关闭时需要授权的操作"
                "（写文件、执行命令、网络请求）会被直接拒绝；开启后 Agent 可以不经确认执行命令、修改文件"
                "（CLI 仍会拒绝它判定为高危的操作），只应在隔离的 Runner 中使用。"
            ),
        }
    ],
}


def _tail(text: str, limit: int = STDERR_TAIL_CHARS) -> str:
    stripped = str(text or "").strip()
    if len(stripped) <= limit:
        return stripped
    return stripped[-limit:]


def _string_list(value: Any, field_name: str) -> list[str]:
    if value in (None, ""):
        return []
    if not isinstance(value, (list, tuple)):
        raise ValueError(f"{field_name} 必须是字符串列表。")
    return [str(item) for item in value]


def _option_bool(value: Any, field_name: str) -> bool:
    if value is None:
        return False
    if isinstance(value, bool):
        return value
    if isinstance(value, int) and value in (0, 1):
        return bool(value)
    if isinstance(value, str):
        normalized = value.strip().lower()
        if normalized in _TRUE_STRINGS:
            return True
        if normalized in _FALSE_STRINGS:
            return False
    raise ValueError(f"选项 {field_name} 必须是布尔值。")


def _stringify_tool_output(content: Any) -> str:
    if content is None:
        return ""
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts: list[str] = []
        for block in content:
            if isinstance(block, dict):
                if block.get("type") == "text":
                    parts.append(str(block.get("text") or ""))
                elif block.get("type") == "image":
                    parts.append("[image]")
                else:
                    parts.append(json.dumps(block, ensure_ascii=False))
            else:
                parts.append(str(block))
        return "\n".join(parts)
    if isinstance(content, dict):
        return json.dumps(content, ensure_ascii=False)
    return str(content)


def _int_or_none(value: Any) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, float):
        return int(value)
    return None


class CodeBuddyProvider:
    """无状态 Provider，解析状态保存在 ``create_parse_state()`` 返回的 dict 中。"""

    def get_metadata(self) -> dict:
        return copy.deepcopy(_METADATA)

    def resolve_presets(self, presets: dict) -> dict:
        resolved: dict[str, Any] = {}
        execution_mode = str(presets.get("execution_mode") or "").strip()
        if execution_mode in ("read_only", "workspace_edit"):
            resolved["skip_permissions"] = False
        elif execution_mode == "auto":
            resolved["skip_permissions"] = True
        return resolved

    def create_parse_state(self) -> dict:
        return {
            "session_id": "",
            "error_emitted": False,
            "current_message_id": "",
            "streamed_message_ids": [],
            "partial_seen": False,
            "text_emitted": False,
            "pending_separator": False,
            # 没有 _messageId 的 assistant 文本（CLI 自己生成的提示，如未登录）先暂存，
            # 若紧接着的 result 报告同样的错误就丢弃，避免同一句错误既出现在正文又出现在 error 中。
            "held_texts": [],
        }

    def build_version_command(self, executable: str) -> list[str]:
        return [str(executable or DEFAULT_EXECUTABLE), "--version"]

    def build_list_models_command(self, executable: str) -> list[str]:
        return [str(executable or DEFAULT_EXECUTABLE), "--help"]

    def parse_models_output(self, stdout: str, stderr: str = "") -> list[str]:
        cleaned = re.sub(r"\x1b\[[0-9;]*[A-Za-z]", "", stdout or "")
        match = re.search(r"Currently supported:\s*\(([^)]+)\)", cleaned, re.DOTALL)
        if not match:
            return []
        return list(dict.fromkeys(item.strip() for item in match.group(1).split(",") if item.strip()))

    def list_models(self, request: dict) -> list[str]:
        env = request.get("env") if isinstance(request.get("env"), dict) else {}
        base_url = str(env.get("CODEBUDDY_BASE_URL") or "").strip().rstrip("/")
        api_key = str(env.get("CODEBUDDY_API_KEY") or env.get("CODEBUDDY_AUTH_TOKEN") or "").strip()
        if not base_url or not api_key:
            return []
        url = f"{base_url}/models" if base_url.endswith("/v1") else f"{base_url}/v1/models"
        headers = {
            "Accept": "application/json",
            "Authorization": f"Bearer {api_key}",
        }
        timeout = float(request.get("timeout_seconds") or 15)
        proxy_url = str(request.get("proxy_url") or "").strip()
        http_request = urllib.request.Request(url, headers=headers, method="GET")
        open_request = (
            urllib.request.build_opener(urllib.request.ProxyHandler({"http": proxy_url, "https": proxy_url})).open
            if proxy_url
            else urllib.request.urlopen
        )
        try:
            with open_request(http_request, timeout=timeout) as response:
                payload = json.loads(response.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            raise RuntimeError(f"拉取 CodeBuddy 模型列表失败（HTTP {exc.code}）。") from exc
        except (urllib.error.URLError, TimeoutError, OSError, ValueError) as exc:
            raise RuntimeError(f"拉取 CodeBuddy 模型列表失败：{exc}") from exc
        items = payload.get("data") if isinstance(payload, dict) else payload
        if not isinstance(items, list):
            return []
        models: list[str] = []
        for item in items:
            if isinstance(item, dict) and item.get("id"):
                models.append(str(item["id"]).strip())
            elif isinstance(item, str) and item.strip():
                models.append(item.strip())
        return list(dict.fromkeys(models))

    def build_command(self, request: dict) -> dict:
        prompt = str(request.get("prompt") or "")
        executable = str(request.get("executable") or "").strip() or DEFAULT_EXECUTABLE
        model = str(request.get("model") or "").strip()
        session_id = str(request.get("native_session_id") or "").strip()
        extra_args = _string_list(request.get("extra_args"), "extra_args")
        options = request.get("options") or {}
        if not isinstance(options, dict):
            raise ValueError("options 必须是对象。")
        skip_permissions = _option_bool(options.get("skip_permissions"), "skip_permissions")

        argv = [
            executable,
            "-p",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
        ]
        if model:
            argv += ["--model", model]
        if session_id:
            argv += ["--resume", session_id]
        if skip_permissions:
            argv.append(SKIP_PERMISSIONS_FLAG)
        temp_files: list[dict[str, str]] = []
        mcp_servers = request.get("mcp_servers") or []
        if mcp_servers:
            runtime_dir = str(request.get("runtime_dir") or "").strip().rstrip("/")
            if not runtime_dir:
                raise ValueError("挂载动态 MCP 时缺少 runtime_dir。")
            mcp_payload: dict[str, Any] = {}
            for server in mcp_servers:
                entry: dict[str, Any] = {"type": "http", "url": str(server["url"])}
                headers = server.get("headers") or {}
                if headers:
                    entry["headers"] = {str(k): str(v) for k, v in headers.items()}
                mcp_payload[str(server["name"])] = entry
            temp_files.append(
                {
                    "rel_path": "mcp.json",
                    "content": json.dumps({"mcpServers": mcp_payload}, ensure_ascii=False),
                    "mode": "0600",
                }
            )
            argv += ["--mcp-config", f"{runtime_dir}/mcp.json"]
        argv += extra_args
        result: dict[str, Any] = {"argv": argv, "stdin": prompt}
        if temp_files:
            result["temp_files"] = temp_files
        return result

    # ------------------------------------------------------------------ parse

    def parse_stdout_line(self, line: str, state: dict) -> list[dict]:
        try:
            text = str(line or "").strip()
            if not text:
                return []
            payload = json.loads(text)
        except (TypeError, ValueError):
            return []
        if not isinstance(payload, dict):
            return []
        try:
            return self._dispatch(payload, state)
        except Exception:  # noqa: BLE001 - 契约要求无法解析的行返回 []
            return []

    def finalize(self, return_code: int, stderr_text: str, state: dict) -> list[dict]:
        events = self._flush_held(state)
        if return_code == 0 or state.get("error_emitted"):
            return events
        message = _tail(stderr_text) or f"{DISPLAY_NAME} 进程异常退出（退出码 {return_code}）。"
        state["error_emitted"] = True
        events.append({"type": "error", "message": message})
        return events

    # --------------------------------------------------------------- helpers

    def _dispatch(self, payload: dict, state: dict) -> list[dict]:
        event_type = payload.get("type")
        if event_type == "system":
            if payload.get("subtype") == "init":
                return self._session_event(payload.get("session_id"), state)
            return []
        if event_type not in ("stream_event", "assistant", "user", "result"):
            return []
        if event_type == "result":
            return self._handle_result(payload, state)
        # 有新的内容行时，先放出之前暂存的文本，保持原有顺序。
        events = self._flush_held(state)
        if event_type == "stream_event":
            events += self._handle_stream_event(payload, state)
        elif event_type == "assistant":
            events += self._handle_assistant(payload, state)
        else:
            events += self._handle_user(payload)
        return events

    @staticmethod
    def _session_event(session_id: Any, state: dict) -> list[dict]:
        value = str(session_id or "").strip()
        if not value or state.get("session_id"):
            return []
        state["session_id"] = value
        return [{"type": "session", "native_session_id": value}]

    @staticmethod
    def _mark_streamed(state: dict) -> None:
        state["partial_seen"] = True
        message_id = state.get("current_message_id") or ""
        streamed = state.setdefault("streamed_message_ids", [])
        if message_id and message_id not in streamed:
            streamed.append(message_id)

    @staticmethod
    def _text_delta(text: str, state: dict) -> dict:
        if state.get("pending_separator"):
            state["pending_separator"] = False
            text = "\n\n" + text
        state["text_emitted"] = True
        return {"type": "delta", "text": text}

    def _block_text_delta(self, text: str, state: dict) -> dict:
        """一段完整文本（非流式增量）：与之前的正文之间空一行。"""
        if state.get("text_emitted"):
            state["pending_separator"] = True
        return self._text_delta(text, state)

    def _flush_held(self, state: dict) -> list[dict]:
        held = state.get("held_texts") or []
        state["held_texts"] = []
        return [self._block_text_delta(text, state) for text in held]

    def _handle_stream_event(self, payload: dict, state: dict) -> list[dict]:
        event = payload.get("event")
        if not isinstance(event, dict):
            return []
        # 子 Agent（Agent 工具）的流式输出带 parent_tool_use_id，不混入主回复。
        if payload.get("parent_tool_use_id"):
            return []
        kind = event.get("type")
        if kind == "message_start":
            message = event.get("message") or {}
            state["current_message_id"] = str(message.get("id") or payload.get("_messageId") or "")
            return []
        if kind == "content_block_start":
            block = event.get("content_block") or {}
            if block.get("type") == "text" and state.get("text_emitted"):
                state["pending_separator"] = True
            return []
        if kind != "content_block_delta":
            return []
        frame_message_id = str(payload.get("_messageId") or "")
        if frame_message_id:
            state["current_message_id"] = frame_message_id
        delta = event.get("delta") or {}
        delta_type = delta.get("type")
        if delta_type == "text_delta":
            self._mark_streamed(state)
            text = str(delta.get("text") or "")
            return [self._text_delta(text, state)] if text else []
        if delta_type == "thinking_delta":
            self._mark_streamed(state)
            thinking = str(delta.get("thinking") or "")
            return [{"type": "thought", "text": thinking}] if thinking else []
        return []

    def _handle_assistant(self, payload: dict, state: dict) -> list[dict]:
        message = payload.get("message")
        if not isinstance(message, dict):
            return []
        content = message.get("content")
        if not isinstance(content, list):
            return []
        is_subagent = bool(payload.get("parent_tool_use_id"))
        frame_message_id = str(payload.get("_messageId") or "")
        message_ids = {value for value in (str(message.get("id") or ""), frame_message_id) if value}
        if message_ids:
            already_streamed = bool(message_ids & set(state.get("streamed_message_ids") or []))
        else:
            already_streamed = bool(state.get("partial_seen"))
        # 模型生成的消息都带 _messageId；没有的是 CLI 自己生成的提示（如「Authentication required ...」）。
        cli_generated = not frame_message_id

        events: list[dict] = []
        for block in content:
            if not isinstance(block, dict):
                continue
            block_type = str(block.get("type") or "")
            if block_type == "text":
                text = str(block.get("text") or "")
                if not text or already_streamed or is_subagent:
                    continue
                if cli_generated:
                    state.setdefault("held_texts", []).append(text)
                else:
                    events.append(self._block_text_delta(text, state))
            elif block_type == "thinking":
                thinking = str(block.get("thinking") or "")
                if thinking and not already_streamed and not is_subagent:
                    events.append({"type": "thought", "text": thinking})
            elif block_type in ("tool_use", "server_tool_use", "mcp_tool_use"):
                events += self._flush_held(state)
                events.append(
                    {
                        "type": "tool_call",
                        "id": str(block.get("id") or ""),
                        "name": str(block.get("name") or block_type),
                        "input": block.get("input") if block.get("input") is not None else {},
                    }
                )
            elif block_type.endswith("_tool_result"):
                events += self._flush_held(state)
                events.append(self._tool_result_event(block))
        return events

    def _handle_user(self, payload: dict) -> list[dict]:
        message = payload.get("message")
        if not isinstance(message, dict):
            return []
        content = message.get("content")
        if not isinstance(content, list):
            return []
        events: list[dict] = []
        for block in content:
            if isinstance(block, dict) and block.get("type") == "tool_result":
                events.append(self._tool_result_event(block))
        return events

    @staticmethod
    def _tool_result_event(block: dict) -> dict:
        return {
            "type": "tool_result",
            "id": str(block.get("tool_use_id") or block.get("id") or ""),
            "output": _stringify_tool_output(block.get("content")),
            "is_error": bool(block.get("is_error")),
        }

    def _handle_result(self, payload: dict, state: dict) -> list[dict]:
        events = self._session_event(payload.get("session_id"), state)
        subtype = str(payload.get("subtype") or "")
        is_error = bool(payload.get("is_error")) or subtype.startswith("error")
        result_text = payload.get("result")
        if is_error:
            messages: list[str] = []
            errors = payload.get("errors")
            if isinstance(errors, list):
                messages = [str(item).strip() for item in errors if str(item or "").strip()]
            if not messages and isinstance(result_text, str) and result_text.strip():
                messages = [result_text.strip()]
            # 暂存的 CLI 提示如果就是这条错误，不再作为正文输出。
            state["held_texts"] = [text for text in state.get("held_texts") or [] if text.strip() not in messages]
            events += self._flush_held(state)
            message = "; ".join(messages) or f"{DISPLAY_NAME} 运行失败（{subtype or 'error'}）。"
            state["error_emitted"] = True
            events.append({"type": "error", "message": message})
        else:
            events += self._flush_held(state)
            if isinstance(result_text, str):
                events.append({"type": "message", "text": result_text})

        usage_event = self._usage_event(payload)
        if usage_event:
            events.append(usage_event)
        return events

    @staticmethod
    def _turn_usage(payload: dict) -> dict | None:
        meta = payload.get("_meta")
        if not isinstance(meta, dict):
            return None
        turn_usage = meta.get(TURN_USAGE_META_KEY)
        if not isinstance(turn_usage, dict):
            return None
        total = turn_usage.get("total")
        if not isinstance(total, dict) or not isinstance(total.get("usage"), dict):
            return None
        return total["usage"]

    @classmethod
    def _usage_event(cls, payload: dict) -> dict | None:
        # result.usage 是会话累计值，优先用本轮的 turnUsage；老版本没有 turnUsage 时才退回 result.usage。
        usage = cls._turn_usage(payload)
        if usage is None:
            usage = payload.get("usage") if isinstance(payload.get("usage"), dict) else {}
        event: dict[str, Any] = {}
        input_tokens = _int_or_none(usage.get("input_tokens"))
        cache_creation = _int_or_none(usage.get("cache_creation_input_tokens"))
        cache_read = _int_or_none(usage.get("cache_read_input_tokens"))
        output_tokens = _int_or_none(usage.get("output_tokens"))
        if input_tokens is not None or cache_creation is not None or cache_read is not None:
            # CodeBuddy 的 input_tokens 取自模型的 prompt_tokens，已包含缓存命中与写入；
            # 若某个模型按 Anthropic 口径上报（input_tokens 小于缓存之和），则把缓存加回去。
            total_input = input_tokens or 0
            cached = (cache_read or 0) + (cache_creation or 0)
            if total_input < cached:
                total_input += cached
            event["input_tokens"] = total_input
        if output_tokens is not None:
            event["output_tokens"] = output_tokens
        if cache_read is not None:
            event["cache_read_tokens"] = cache_read
        cost = payload.get("total_cost_usd")
        # CodeBuddy 按 credits 计费，total_cost_usd 恒为 0；为 0 时不上报，避免显示成“免费”。
        if isinstance(cost, (int, float)) and not isinstance(cost, bool) and cost > 0:
            event["cost_usd"] = float(cost)
        duration = _int_or_none(payload.get("duration_ms"))
        if duration is not None:
            event["duration_ms"] = duration
        if not event:
            return None
        return {"type": "usage", **event}
